//! `fae watermark`

use clap::Args;
use fae_server::desktop::{Given, Leaked, Photo, Size, audit_file, find_watermark};
use std::path::PathBuf;

/// One corner in the picture, such as `120,45`.
type Corner = (f32, f32);

#[derive(Args)]
pub struct Command {
    /// The picture, as PNG or JPEG. A screenshot works as it is, and so does a part of one
    picture: PathBuf,
    /// The size that the desktop had, such as 1920x1080. A photo needs this, and so does a picture that was
    /// made larger or smaller
    #[arg(long, value_name = "WIDTHxHEIGHT")]
    screen: Option<Size>,
    /// Where the corners of the desktop are in the picture, in its pixels: the upper left, upper right,
    /// lower right and lower left one [default: the corners of the picture]
    #[arg(long, num_args = 4, value_name = "X,Y", value_parser = corner, requires = "screen")]
    corners: Option<Vec<Corner>>,
    /// The audit log that says who had which watermark [default: that of your own desktops]
    #[arg(long)]
    log: Option<PathBuf>,
}

fn corner(text: &str) -> Result<Corner, String> {
    let number = |text: &str| text.trim().parse().ok();
    let both = text.split_once(',');
    let both = both.and_then(|(x, y)| Some((number(x)?, number(y)?)));
    both.ok_or_else(|| "A corner is two numbers, such as 120,45".into())
}

impl Command {
    pub fn run(self) -> Result<String, String> {
        let log = self.log.map_or_else(audit_file, Ok)?;
        let given = Given::all(&log)?;
        if given.is_empty() {
            return Err(format!(
                "Nobody in {} got a hidden watermark",
                log.display()
            ));
        }
        let picture = Leaked::load(&self.picture)?;
        let photo = self.screen.map(|screen| {
            let width = picture.width as f32;
            let height = (picture.light.len() / picture.width) as f32;
            let whole = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
            let corners = self.corners.and_then(|corners| corners.try_into().ok());
            Photo {
                screen,
                corners: corners.unwrap_or(whole),
            }
        });
        let found = find_watermark(&picture, photo.as_ref(), &given);
        let found = found.ok_or("None of the watermarks in the log is in this picture")?;
        let desktop = found.desktop.map(|number| format!(" :{number}"));
        Ok(format!(
            "{} had this picture, on the desktop{} of {}. They got this watermark at {}",
            found.person,
            desktop.unwrap_or_default(),
            found.owner,
            found.time
        ))
    }
}
