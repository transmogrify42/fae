//! What the samples of an app look like, and how they become ours.

use fae_sound::Sample;
use pulseaudio::protocol::{
    ChannelMap, ChannelPosition, FormatEncoding, FormatInfo, Prop, SampleFormat, SampleSpec,
    stream::StreamFlags,
};
use std::collections::VecDeque;
use std::ops::RangeInclusive;

/// What apps get that leave it to us.
pub const OURS: SampleSpec = SampleSpec {
    format: SampleFormat::Float32Le,
    channels: 2,
    sample_rate: fae_sound::RATE,
};

/// The rates that apps can have.
pub const RATES: RangeInclusive<u32> = 1000..=384_000;

/// How loud the channels are for each ear that belong to neither of them, or to the back.
const SHARED: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// What an app says about the sound that it plays or records.
pub struct Wanted<'a> {
    pub spec: SampleSpec,
    pub map: ChannelMap,
    pub formats: &'a [FormatInfo],
    pub flags: StreamFlags,
}

/// Finds out what it gets. None if that isn't plain sound.
pub fn choose(wanted: &Wanted) -> Option<(SampleSpec, ChannelMap)> {
    let (mut spec, mut map) = (wanted.spec, wanted.map);
    if spec.format == SampleFormat::Invalid || spec.channels == 0 {
        // Newer apps list what they could give instead.
        let format =
            (wanted.formats.iter()).find(|format| format.encoding == FormatEncoding::Pcm)?;
        spec = describe(format);
        map = ChannelMap::empty();
    }
    let flags = &wanted.flags;
    if flags.fix_format {
        spec.format = OURS.format;
    }
    if flags.fix_rate {
        spec.sample_rate = OURS.sample_rate;
    }
    if flags.fix_channels {
        spec.channels = OURS.channels;
        map = ChannelMap::stereo();
    }
    let is_possible = (1..=32).contains(&spec.channels)
        // Meters only need a few numbers in a second.
        && (RATES.contains(&spec.sample_rate) || flags.peak_detect)
        && width(spec.format).is_some();
    if map.num_channels() != spec.channels {
        map = usual_map(spec.channels);
    }
    is_possible.then_some((spec, map))
}

/// Reads what is given, and takes ours for the rest. The values are JSON.
fn describe(format: &FormatInfo) -> SampleSpec {
    let text = |prop| {
        let value = std::str::from_utf8(format.props.get(prop)?).ok()?;
        Some(value.trim_end_matches('\0').trim_matches('"'))
    };
    let number = |prop| text(prop)?.parse::<u32>().ok();
    let samples = match text(Prop::FormatSampleFormat) {
        Some("u8") => SampleFormat::U8,
        Some("s16le") => SampleFormat::S16Le,
        Some("s16be") => SampleFormat::S16Be,
        Some("float32le") => SampleFormat::Float32Le,
        Some("float32be") => SampleFormat::Float32Be,
        Some("s32le") => SampleFormat::S32Le,
        Some("s32be") => SampleFormat::S32Be,
        Some("s24le") => SampleFormat::S24Le,
        Some("s24be") => SampleFormat::S24Be,
        Some("s24-32le") => SampleFormat::S24In32Le,
        Some("s24-32be") => SampleFormat::S24In32Be,
        _ => OURS.format,
    };
    let channels = number(Prop::FormatChannels).and_then(|count| count.try_into().ok());
    SampleSpec {
        format: samples,
        channels: channels.unwrap_or(OURS.channels),
        sample_rate: number(Prop::FormatRate).unwrap_or(OURS.sample_rate),
    }
}

/// How many bytes a sample has. None for formats that nothing uses any more.
fn width(format: SampleFormat) -> Option<usize> {
    Some(match format {
        SampleFormat::U8 => 1,
        SampleFormat::S16Le | SampleFormat::S16Be => 2,
        SampleFormat::S24Le | SampleFormat::S24Be => 3,
        SampleFormat::Float32Le
        | SampleFormat::Float32Be
        | SampleFormat::S32Le
        | SampleFormat::S32Be
        | SampleFormat::S24In32Le
        | SampleFormat::S24In32Be => 4,
        _ => return None,
    })
}

/// How many bytes all channels have together.
pub fn frame(spec: SampleSpec) -> usize {
    width(spec.format).unwrap_or(1) * usize::from(spec.channels)
}

/// The byte that silence is made of.
pub fn silence(format: SampleFormat) -> u8 {
    if format == SampleFormat::U8 { 0x80 } else { 0 }
}

/// The order in which apps have their channels unless they say otherwise.
fn usual_map(channels: u8) -> ChannelMap {
    use ChannelPosition as P;
    let order = [
        P::FrontLeft,
        P::FrontRight,
        P::FrontCenter,
        P::Lfe,
        P::RearLeft,
        P::RearRight,
        P::SideLeft,
        P::SideRight,
    ];
    match channels {
        1 => ChannelMap::mono(),
        4 => ChannelMap::new([P::FrontLeft, P::FrontRight, P::RearLeft, P::RearRight]),
        _ => ChannelMap::new((0..usize::from(channels)).map(|index| {
            let place = order.get(index);
            place.copied().unwrap_or(P::Aux0)
        })),
    }
}

/// How loud a channel is on the left and on the right.
fn ear(position: ChannelPosition) -> Sample {
    use ChannelPosition as P;
    match position {
        P::Mono => [1.0, 1.0],
        P::FrontLeft | P::FrontLeftOfCenter | P::TopFrontLeft => [1.0, 0.0],
        P::FrontRight | P::FrontRightOfCenter | P::TopFrontRight => [0.0, 1.0],
        P::RearLeft | P::SideLeft | P::TopRearLeft => [SHARED, 0.0],
        P::RearRight | P::SideRight | P::TopRearRight => [0.0, SHARED],
        P::FrontCenter | P::RearCenter | P::TopCenter | P::TopFrontCenter | P::TopRearCenter => {
            [SHARED, SHARED]
        }
        // Headphones and small speakers can't play what a subwoofer gets.
        _ => [0.0, 0.0],
    }
}

/// How much of the left and of the right goes to each channel that an app records.
pub fn channels(map: &ChannelMap) -> Vec<Sample> {
    let share = |position| {
        let [left, right] = ear(position);
        let all = (left + right).max(f32::EPSILON);
        [left / all, right / all]
    };
    map.into_iter().map(share).collect()
}

/// The same for what apps play, for all channels together.
pub fn ears(map: &ChannelMap) -> Vec<Sample> {
    let ears: Vec<_> = map.into_iter().map(ear).collect();
    // Many channels together must not get too loud.
    let sum = |side: usize| ears.iter().map(|ear: &Sample| ear[side]).sum::<f32>();
    let most = sum(0).max(sum(1)).max(1.0);
    ears.iter()
        .map(|[left, right]| [left / most, right / most])
        .collect()
}

/// Takes this many frames out of `bytes`. `volumes` are those of the channels for each ear.
pub fn take(
    bytes: &mut VecDeque<u8>,
    count: usize,
    spec: SampleSpec,
    volumes: &[Sample],
) -> Vec<Sample> {
    let width = width(spec.format).unwrap_or(1);
    let taken: Vec<u8> = bytes.drain(..count * frame(spec)).collect();
    let frames = taken.chunks_exact(frame(spec)).map(|frame| {
        let mut sum = [0.0; 2];
        for (sample, [left, right]) in frame.chunks_exact(width).zip(volumes) {
            let sample = read(spec.format, sample);
            sum[0] += sample * left;
            sum[1] += sample * right;
        }
        sum
    });
    frames.collect()
}

/// Adds `sound` to `bytes`, the other way around.
pub fn give(bytes: &mut Vec<u8>, sound: &[Sample], spec: SampleSpec, volumes: &[Sample]) {
    for sample in sound {
        for volume in volumes {
            write(
                spec.format,
                sample[0] * volume[0] + sample[1] * volume[1],
                bytes,
            );
        }
    }
}

fn write(format: SampleFormat, sample: f32, to: &mut Vec<u8>) {
    // This also keeps it between the largest numbers.
    let whole = (f64::from(sample) * 2_147_483_648.0) as i32;
    let [a, b, c, d] = whole.to_le_bytes();
    match format {
        SampleFormat::U8 => to.push(d ^ 0x80),
        SampleFormat::S16Le => to.extend([c, d]),
        SampleFormat::S16Be => to.extend([d, c]),
        SampleFormat::S24Le => to.extend([b, c, d]),
        SampleFormat::S24Be => to.extend([d, c, b]),
        SampleFormat::S24In32Le => to.extend([b, c, d, 0]),
        SampleFormat::S24In32Be => to.extend([0, d, c, b]),
        SampleFormat::S32Le => to.extend([a, b, c, d]),
        SampleFormat::S32Be => to.extend([d, c, b, a]),
        SampleFormat::Float32Be => to.extend(sample.to_be_bytes()),
        _ => to.extend(sample.to_le_bytes()),
    }
}

/// From minus one to one.
fn read(format: SampleFormat, bytes: &[u8]) -> f32 {
    // Whole numbers become ones of 32 bits first.
    let whole = |bytes: [u8; 4]| i32::from_le_bytes(bytes) as f32 / 2_147_483_648.0;
    let sound = match (format, bytes) {
        (SampleFormat::U8, &[a]) => (f32::from(a) - 128.0) / 128.0,
        (SampleFormat::S16Le, &[a, b]) | (SampleFormat::S16Be, &[b, a]) => whole([0, 0, a, b]),
        (SampleFormat::S24Le, &[a, b, c])
        | (SampleFormat::S24Be, &[c, b, a])
        | (SampleFormat::S24In32Le, &[a, b, c, _])
        | (SampleFormat::S24In32Be, &[_, c, b, a]) => whole([0, a, b, c]),
        (SampleFormat::S32Le, &[a, b, c, d]) | (SampleFormat::S32Be, &[d, c, b, a]) => {
            whole([a, b, c, d])
        }
        (SampleFormat::Float32Le, &[a, b, c, d]) | (SampleFormat::Float32Be, &[d, c, b, a]) => {
            f32::from_le_bytes([a, b, c, d])
        }
        _ => 0.0,
    };
    // One wrong number would silence everything that is mixed with it.
    if sound.is_finite() { sound } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_mean_the_same_in_every_format() {
        for (format, bytes) in [
            (SampleFormat::U8, &[0x40][..]),
            (SampleFormat::S16Le, &[0, 0xc0]),
            (SampleFormat::S16Be, &[0xc0, 0]),
            (SampleFormat::S24Le, &[0, 0, 0xc0]),
            (SampleFormat::S24Be, &[0xc0, 0, 0]),
            (SampleFormat::S24In32Le, &[0, 0, 0xc0, 9]),
            (SampleFormat::S24In32Be, &[9, 0xc0, 0, 0]),
            (SampleFormat::S32Le, &[0, 0, 0, 0xc0]),
            (SampleFormat::S32Be, &[0xc0, 0, 0, 0]),
            (SampleFormat::Float32Le, &(-0.5_f32).to_le_bytes()),
            (SampleFormat::Float32Be, &(-0.5_f32).to_be_bytes()),
        ] {
            assert_eq!(read(format, bytes), -0.5, "{format:?}");
            let mut written = Vec::new();
            for sample in [-0.5, 1.5, -1.5] {
                write(format, sample, &mut written);
            }
            let size = bytes.len();
            assert_eq!(read(format, &written[..size]), -0.5, "{format:?}");
            assert!(read(format, &written[size..2 * size]) > 0.99, "{format:?}");
            assert!(read(format, &written[2 * size..]) <= -1.0, "{format:?}");
        }
        assert_eq!(read(SampleFormat::Float32Le, &f32::NAN.to_le_bytes()), 0.0);
    }

    #[test]
    fn many_channels_become_two() {
        assert_eq!(ears(&ChannelMap::mono()), [[1.0, 1.0]]);
        assert_eq!(ears(&ChannelMap::stereo()), [[1.0, 0.0], [0.0, 1.0]]);
        let six = ears(&usual_map(6));
        assert!((six.iter().map(|ear| ear[0]).sum::<f32>() - 1.0).abs() < 0.001);
        assert_eq!(six[3], [0.0, 0.0]);
        // And the other way around.
        assert_eq!(channels(&ChannelMap::mono()), [[0.5, 0.5]]);
        assert_eq!(channels(&ChannelMap::stereo()), [[1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn newer_apps_describe_their_sound() {
        let mut format = FormatInfo::new(FormatEncoding::Pcm);
        format.props.set(Prop::FormatSampleFormat, c"\"s16le\"");
        format.props.set(Prop::FormatRate, c"44100");
        format.props.set(Prop::FormatChannels, c"1");
        let mut formats = [format];
        let choose = |formats: &[FormatInfo]| {
            super::choose(&Wanted {
                spec: SampleSpec::default(),
                map: ChannelMap::empty(),
                formats,
                flags: StreamFlags::default(),
            })
        };
        let (spec, map) = choose(&formats).unwrap();
        assert_eq!((spec.sample_rate, spec.channels), (44_100, 1));
        assert_eq!(spec.format, SampleFormat::S16Le);
        assert_eq!(map, ChannelMap::mono());
        formats[0].encoding = FormatEncoding::Ac3Iec61937;
        assert!(choose(&formats).is_none());
    }
}
