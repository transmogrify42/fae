//! Makes a video that every player understands of a recording, or of a part of it. A recording has the
//! video, the original pixels over it, what people showed each other, and the sound one by one, so
//! all of this comes together here and is encoded once more.

mod drawings;
mod film;
mod mixing;
mod scene;

use super::Size;
use super::recordings::{Recording, has_space, messages};
use fae_protocol::ToClient;
use film::Film;
use mixing::Mixing;
use scene::Scene;
use std::collections::HashMap;
use std::fs::File;
use std::ops::Range;

/// Pictures that are closer to each other than this become one, in milliseconds. That is 60 each
/// second at most.
const CLOSE: u32 = 16;

/// Players and editors like videos better in which a picture doesn't stay for longer than this.
const LONGEST: u32 = 1000;

/// What is known about a part before it is made.
struct Plan {
    pieces: Vec<u64>,
    /// How large the desktop was most of the time. A video always has the same size.
    size: Size,
    has_sound: bool,
    /// Not more pictures than this.
    pictures: usize,
}

impl Plan {
    fn new(recording: &Recording, part: &Range<u32>) -> Result<Self, String> {
        let mut pieces = Vec::new();
        let mut ends = recording.pieces.iter().skip(1);
        for piece in &recording.pieces {
            let end = ends.next().map_or(u128::MAX, |next| next.start.as_millis());
            if end > part.start.into() && piece.start.as_millis() < part.end.into() {
                pieces.push(piece.number);
            }
        }
        let mut sizes: HashMap<(u16, u16), u32> = HashMap::new();
        let mut now = None;
        let mut plan = Self {
            pieces,
            size: Size {
                width: 0,
                height: 0,
            },
            has_sound: false,
            pictures: (part.len() / LONGEST as usize) + 2,
        };
        for number in &plan.pieces {
            for (at, message) in messages(&recording.read(*number)?) {
                match message.to_client() {
                    Ok(Some(ToClient::Picture(picture))) => {
                        plan.pictures += 1;
                        let size = (picture.width, picture.height);
                        let at = at.clamp(part.start, part.end);
                        let (last, since) = now.unwrap_or((size, part.start));
                        *sizes.entry(last).or_default() += at - since;
                        now = Some((size, at));
                    }
                    Ok(Some(ToClient::Shown(_))) => plan.pictures += 1,
                    Ok(Some(ToClient::Sound { .. } | ToClient::Voices { .. })) => {
                        plan.has_sound = true;
                    }
                    _ => {}
                }
            }
        }
        let (last, since) = now.ok_or("There is nothing to see in this part")?;
        *sizes.entry(last).or_default() += part.end - since;
        let longest = sizes.into_iter().max_by_key(|(_, time)| *time);
        let (width, height) = longest.map_or(last, |(size, _)| size);
        plan.size = Size { width, height };
        // Each one can be followed by one in which a pointer hides.
        plan.pictures *= 2;
        Ok(plan)
    }
}

/// Makes the video of this part, in milliseconds since the recording started. `go_on` hears how much
/// is done, in percent, and says whether anybody still wants it. None if nobody does. The file has no
/// name, so it is gone when nobody has it open.
pub fn export(
    recording: &Recording,
    part: Range<u32>,
    mut go_on: impl FnMut(u8) -> bool,
) -> Result<Option<File>, String> {
    let end = u32::try_from(recording.end.as_millis()).unwrap_or(u32::MAX);
    let first = recording.pieces.first();
    let first = first.map_or(0, |piece| piece.start.as_millis() as u32);
    let part = part.start.max(first)..part.end.min(end);
    if part.is_empty() {
        return Err("There is nothing in this part of the recording".into());
    }
    let full = || "There isn't enough space on the disk of this computer".to_owned();
    if !has_space(&recording.folder) {
        return Err(full());
    }
    let plan = Plan::new(recording, &part)?;
    // What it holds isn't encrypted. Without a name, nobody else can open it, and it can't be left
    // behind.
    let file = tempfile::tempfile_in(&recording.folder);
    let file = file.map_err(|reason| format!("Can't make a file for the video: {reason}"))?;
    let length = part.end - part.start;
    let mut film = Film::new(file, &plan, length)?;
    let mut scene = Scene::new(plan.size);
    let mut mixing = plan.has_sound.then(Mixing::new).transpose()?;
    // When the last picture came, and since when another one is needed.
    let mut shown: Option<u32> = None;
    let mut due = Some(0);
    let mut percent = None;
    for number in &plan.pieces {
        let piece = recording.read(*number)?;
        for (at, message) in messages(&piece) {
            if at >= part.end {
                break;
            }
            let now = at.saturating_sub(part.start);
            if at >= part.start {
                draw_until(now, &mut scene, &mut film, &mut shown, &mut due)?;
                if let Some(mixing) = &mut mixing {
                    mixing.go_on(now, &mut film)?;
                }
                let done = (u64::from(now) * 100 / u64::from(length)) as u8;
                if percent != Some(done) {
                    percent = Some(done);
                    if !go_on(done) {
                        return Ok(None);
                    }
                    if !has_space(&recording.folder) {
                        return Err(full());
                    }
                }
            }
            let has_changed = match message.to_client() {
                Ok(Some(ToClient::Picture(picture))) => scene.see(&picture),
                Ok(Some(ToClient::Shown(shown))) => {
                    scene.drawings.add(shown, now);
                    true
                }
                Ok(Some(ToClient::People(people))) => {
                    scene.drawings.set_people(&people);
                    false
                }
                Ok(Some(ToClient::Sound { number, packet })) if let Some(mixing) = &mut mixing => {
                    let at = i64::from(at) - i64::from(part.start);
                    mixing.add(mixing::DESKTOP, at, number, packet);
                    false
                }
                Ok(Some(ToClient::Voices { number, packet })) if let Some(mixing) = &mut mixing => {
                    let at = i64::from(at) - i64::from(part.start);
                    mixing.add(mixing::VOICES, at, number, packet);
                    false
                }
                _ => false,
            };
            if has_changed {
                due.get_or_insert(now);
            }
        }
    }
    draw_until(length, &mut scene, &mut film, &mut shown, &mut due)?;
    if let Some(mut mixing) = mixing {
        mixing.finish(length, &mut film)?;
    }
    film.finish(length).map(Some)
}

/// Draws the pictures that are needed before then. What happened shortly after one is in it already.
fn draw_until(
    now: u32,
    scene: &mut Scene,
    film: &mut Film,
    shown: &mut Option<u32>,
    due: &mut Option<u32>,
) -> Result<(), String> {
    // Until something has come, there is nothing to draw. The first picture is there from the start.
    while scene.has_video() {
        let next = [
            *due,
            scene.drawings.next_fade(),
            shown.map(|shown| shown + LONGEST),
        ];
        let next = next.into_iter().flatten().min().unwrap_or(0);
        let at = shown.map_or(0, |shown| next.max(shown + CLOSE));
        if at + if shown.is_some() { CLOSE } else { 1 } > now {
            break;
        }
        *due = None;
        scene.drawings.fade(at);
        film.show(at, scene.draw())?;
        *shown = Some(at);
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::desktop::recordings::Store;
    use crate::desktop::recordings::tests::{about, store};
    use fae_protocol::{
        Access, Format, Line, Look, Person, Picture, Point, Pointer, Shown, Strip, Tool,
    };
    use fae_sound::{FRAME, RATE};
    use fae_strips::{Packer, SIDE};
    use rusty_aac::AacDecoder;
    use rusty_h264::{Decoder, YuvFrame};
    use shiguredo_mp4::TrackKind;
    use shiguredo_mp4::demux::{Input, Mp4FileDemuxer};
    use std::io::{Read, Seek, SeekFrom};
    use std::time::Duration;

    const WIDTH: usize = 320;
    const HEIGHT: usize = 200;

    /// Each picture has another gray, and a white square in the middle of the third row.
    fn film(encoder: &mut fae_x264::Encoder, number: u64, gray: u8) -> Vec<u8> {
        let planes = [(1, gray), (4, 128), (4, 128)];
        let planes = planes.map(|(part, value)| vec![value; WIDTH * HEIGHT / part]);
        let picture = fae_x264::Picture {
            planes: planes.each_ref().map(|plane| &plane[..]),
            strides: [WIDTH, WIDTH / 2, WIDTH / 2],
        };
        let whole = number == 0;
        let frame = encoder.show(picture, whole, 100_000).unwrap();
        let mut wanted = vec![false; WIDTH / SIDE];
        wanted[10] = true;
        let white = vec![255; WIDTH * SIDE * 4];
        let strip = Strip {
            row: 2,
            blocks: vec![10, 1].into(),
            pixels: Packer::default()
                .pack(&white, WIDTH, &wanted)
                .unwrap()
                .into(),
        };
        let picture = Picture {
            number,
            whole,
            width: WIDTH as u16,
            height: HEIGHT as u16,
            format: Format::H264,
            data: frame.data,
            color: &[],
            coarse: &[],
            strips: if whole { vec![strip] } else { Vec::new() },
            exact: &[50, 1],
        };
        ToClient::Picture(picture).to_bytes()
    }

    fn someone_points() -> Vec<u8> {
        let point = |x, y| Point { x, y };
        ToClient::Shown(Shown {
            pointers: vec![Pointer {
                person: 1,
                place: point(250, 120),
                look: Look::Arrow,
            }],
            lines: vec![Line {
                person: 1,
                starts: true,
                points: vec![point(20, 150), point(100, 150)],
                tool: Tool::Pen,
                number: 1,
                text: String::new(),
                size: 0,
            }],
            ..Shown::default()
        })
        .to_bytes()
    }

    struct Made {
        /// How long each picture stays, in milliseconds.
        stays: Vec<u32>,
        pictures: Vec<YuvFrame>,
        sound: Vec<f32>,
    }

    fn open(mut file: File) -> Made {
        let mut all = Vec::new();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_to_end(&mut all).unwrap();
        let mut demuxer = Mp4FileDemuxer::new();
        demuxer.handle_input(Input {
            position: 0,
            data: &all,
        });
        let mut made = Made {
            stays: Vec::new(),
            pictures: Vec::new(),
            sound: Vec::new(),
        };
        let mut video = Decoder::new();
        let mut sound = AacDecoder::with_config_bytes(&[0x11, 0x90]).unwrap();
        while let Some(sample) = demuxer.next_sample().unwrap() {
            let data = &all[sample.data_offset as usize..][..sample.data_size];
            if sample.track.kind == TrackKind::Audio {
                made.sound.extend(sound.decode(data, None).unwrap().samples);
                continue;
            }
            // The decoder wants what is the same for all pictures first.
            let mut stream = Vec::new();
            if let Some(shiguredo_mp4::boxes::SampleEntry::Avc1(entry)) = sample.sample_entry {
                let about = entry.avcc_box.sps_list.iter();
                for unit in about.chain(&entry.avcc_box.pps_list) {
                    stream.extend_from_slice(&[0, 0, 0, 1]);
                    stream.extend_from_slice(unit);
                }
            }
            let mut rest = data;
            while let Some((length, after)) = rest.split_first_chunk() {
                let (unit, after) = after.split_at(u32::from_be_bytes(*length) as usize);
                stream.extend_from_slice(&[0, 0, 0, 1]);
                stream.extend_from_slice(unit);
                rest = after;
            }
            made.stays.push(sample.duration);
            made.pictures.extend(video.decode(&stream).unwrap());
        }
        made
    }

    /// Someone draws and points, there is a tone, and the picture changes once. Returns its id.
    pub fn record(store: &Store) -> String {
        let recorder = store.record(about()).unwrap();
        let mut encoder = fae_x264::Encoder::new(fae_x264::Settings {
            width: WIDTH as u16,
            height: HEIGHT as u16,
            full_color: false,
            frames_per_second: 60,
            threads: 1,
            quality: 20,
            is_fast: false,
            more_effort: false,
        })
        .unwrap();
        let mut sound = fae_sound::Encoder::new().unwrap();
        recorder.keep(true, &film(&mut encoder, 0, 60).into());
        let person = Person {
            number: 1,
            name: "Zoe".into(),
            access: Access::Owner,
            is_you: false,
            asks_for_control: false,
            is_agent: false,
            picture: Vec::new().into(),
        };
        recorder.keep(false, &ToClient::People(vec![person]).to_bytes().into());
        for number in 0..60 {
            let tone = |at: usize| [(at as f32 * 0.1).sin() * 0.5; 2];
            let packet = sound.encode(&std::array::from_fn::<_, FRAME, _>(tone));
            let packet = ToClient::Sound {
                number,
                packet: &packet,
            };
            recorder.keep(false, &packet.to_bytes().into());
            if number == 20 {
                recorder.keep(false, &someone_points().into());
            }
            if number == 40 {
                recorder.keep(false, &film(&mut encoder, 1, 160).into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let id = recorder.id.clone();
        recorder.end().unwrap();
        id
    }

    #[test]
    fn a_part_becomes_a_video_with_everything_in_it() {
        let store = store("exporting");
        let recording = store.find(&record(&store)).unwrap();
        let made = export(&recording, 0..u32::MAX, |_| true).unwrap().unwrap();
        let made = open(made);
        let length = recording.end.as_millis() as u32;
        // Before the first picture, there is nothing.
        let empty = recording.pieces[0].start.as_millis() as u32;
        assert_eq!(made.stays.iter().sum::<u32>(), length - empty);
        assert_eq!(made.pictures.len(), 3);
        let light = |picture: usize, x: usize, y: usize| made.pictures[picture].y[y * WIDTH + x];
        let is_near = |value: u8, wanted: u8| value.abs_diff(wanted) <= 4;
        assert!(is_near(light(0, 5, 5), 60) && is_near(light(2, 5, 5), 160));
        // What was still, what was drawn, and the pointer.
        assert!(is_near(light(0, 168, 40), 235) && is_near(light(2, 168, 40), 235));
        assert!(is_near(light(0, 60, 150), 60) && light(1, 60, 150) > 65);
        assert!(is_near(light(0, 256, 126), 60) && light(1, 256, 126) > 65);
        let samples = length as f32 / 1000.0 * RATE as f32;
        assert!((made.sound.len() as f32 / 2.0 - samples).abs() < 3000.0);
        let loudest = made
            .sound
            .iter()
            .fold(0.0_f32, |most, one| most.max(one.abs()));
        assert!((0.4..0.7).contains(&loudest), "{loudest}");

        // Only the end, which starts with what was there already.
        let part = export(&recording, 300..length, |_| true).unwrap();
        let part = open(part.unwrap());
        assert_eq!(part.stays.iter().sum::<u32>(), length - 300);
        assert!(part.pictures[0].y[150 * WIDTH + 60] > 65);

        assert!(export(&recording, 0..length, |_| false).unwrap().is_none());
        assert!(export(&recording, length..length + 5, |_| true).is_err());
        store.delete(&recording.id).unwrap();
    }
}
