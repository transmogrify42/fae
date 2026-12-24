//! Which app someone uses. macOS only tells programs that control the computer about the titles of
//! windows, so there are none.

use crate::desktop::recordings::Front;
use objc2_app_kit::NSWorkspace;

pub struct InFront;

impl InFront {
    /// Empty if there is none.
    pub fn now(&mut self) -> Front {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication();
        let name = app.and_then(|app| app.localizedName());
        Front {
            app: name.map_or_else(String::new, |name| name.to_string()),
            title: String::new(),
            kind: String::new(),
        }
    }

    /// Nobody has needed this yet.
    pub fn area(&self) -> Option<[i32; 4]> {
        None
    }

    /// Nor this.
    pub fn icon(&self) -> Option<Vec<u8>> {
        None
    }
}
