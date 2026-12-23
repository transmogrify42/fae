//! The picture of a desktop's owner, for the others who are connected.
//!
//! It is the one that they have chosen already: at the provider they signed in with, or for their
//! account on this computer. This all runs as the owner, so it can't read or reach more than they
//! could themselves.

use super::account::{account, own_name};
use super::viewers::Viewers;
use crate::web;
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageReader, Limits, Rgba, RgbaImage};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::PathBuf;

/// The largest file, and the most pixels on each side, that this reads.
const LARGEST: u64 = 8 << 20;
const WIDEST: u32 = 8192;

/// Sharp at the size that clients show, on screens with small pixels too.
const SIDE: u32 = 128;

/// Shows it as soon as it is there. Nothing waits for it.
pub fn find(viewers: Viewers) {
    let search = move || {
        if let Some(picture) = from_provider().or_else(from_account) {
            viewers.set_portrait(picture);
        }
    };
    let _ = std::thread::Builder::new()
        .name("portrait".into())
        .spawn(search);
}

fn from_provider() -> Option<Vec<u8>> {
    let address = account().picture.as_ref()?;
    prepare(&fetch(address).or_else(|| {
        log!("Can't get your picture from your sign-in provider");
        None
    })?)
}

fn fetch(address: &str) -> Option<Vec<u8>> {
    // Encrypted, also after a redirect.
    let request = web::agent(3).get(address).config().https_only(true).build();
    let answer = request.call().ok()?;
    let is_there = answer.status().is_success();
    let mut body = answer.into_body();
    let picture = body.with_config().limit(LARGEST).read_to_vec().ok()?;
    is_there.then_some(picture)
}

/// Login screens show the same ones.
fn from_account() -> Option<Vec<u8>> {
    let name = own_name();
    // Several people can share an account, and it would be someone else's.
    if name != account().name {
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let faces = [".face", ".face.icon"].map(|file| Some(home.as_ref()?.join(file)));
    let chosen = PathBuf::from("/var/lib/AccountsService/icons").join(name);
    faces
        .into_iter()
        .flatten()
        .chain([chosen])
        .find_map(|file| {
            let mut picture = Vec::new();
            let file = File::open(file).ok().filter(|file| {
                // Reading some other things would never end.
                file.metadata().is_ok_and(|about| about.is_file())
            })?;
            file.take(LARGEST).read_to_end(&mut picture).ok()?;
            prepare(&picture)
        })
}

/// Cuts out the square in the middle, and leaves out everything else that the file may tell, such
/// as where it was taken.
fn prepare(file: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(WIDEST);
    limits.max_image_height = Some(WIDEST);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let picture = picture.resize_to_fill(SIDE, SIDE, FilterType::Lanczos3);
    // JPEG has nothing that is transparent.
    let mut opaque = RgbaImage::from_pixel(SIDE, SIDE, Rgba([255; 4]));
    imageops::overlay(&mut opaque, &picture.to_rgba8(), 0, 0);
    let mut small = Cursor::new(Vec::new());
    DynamicImage::from(opaque)
        .to_rgb8()
        .write_to(&mut small, image::ImageFormat::Jpeg)
        .ok()?;
    Some(small.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portraits_are_small_squares_from_the_middle() {
        // Blue at the sides, and nothing in the middle.
        let wide = RgbaImage::from_fn(900, 300, |x, _| {
            Rgba([0, 0, 255, if (300..600).contains(&x) { 0 } else { 255 }])
        });
        let mut file = Cursor::new(Vec::new());
        wide.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let small = prepare(file.get_ref()).unwrap();
        assert!(small.len() < 8 << 10);
        let small = image::load_from_memory(&small).unwrap().to_rgb8();
        assert_eq!(small.dimensions(), (SIDE, SIDE));
        assert!(small.get_pixel(64, 64).0.iter().all(|&color| color > 250));

        assert!(prepare(b"no picture").is_none());
        assert!(prepare(&file.get_ref()[..500]).is_none());
    }
}
