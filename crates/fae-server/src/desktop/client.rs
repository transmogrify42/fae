//! What a desktop knows about the program and the computer that someone uses.

use super::strangers::Origin;

#[derive(Debug, Clone, Copy, Default)]
pub struct Client {
    /// None if they come through the desktop's own folder.
    pub origin: Option<Origin>,
    /// Whether someone whom the administrator trusts says that the computer is managed. Only the
    /// managed service knows this.
    pub is_managed: bool,
    /// Whether the program says that it can keep others from capturing its window.
    pub blocks_capture: bool,
}
