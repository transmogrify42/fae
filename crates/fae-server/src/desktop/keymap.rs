//! Descriptions of keyboards in XKB's text format.

/// A normal keyboard with this layout. None if it could mean anything other than a few of
/// XKB's own files.
pub fn with_layout(layout: &str) -> Option<String> {
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "_-()+".contains(c);
    if layout.is_empty() || layout.len() > 200 || !layout.chars().all(is_safe) {
        return None;
    }
    Some(format!(
        r#"xkb_keymap {{
            xkb_keycodes {{ include "evdev+aliases(qwerty)" }};
            xkb_types {{ include "complete" }};
            xkb_compat {{ include "complete" }};
            xkb_symbols {{ include "pc+{layout}+inet(evdev)" }};
        }};"#
    ))
}

/// Makes a viewer's own keymap usable here. None if that isn't possible. This is against
/// accidents: whoever wants to harm the desktop on purpose can do that by typing.
pub fn checked(keymap: &str) -> Option<String> {
    // Complete ones have about 60 KB, and no need for this computer's files.
    let has_file = keymap.to_ascii_lowercase().contains("include");
    // XKB's library can't take a zero.
    if keymap.len() > 1 << 20 || has_file || keymap.contains('\0') {
        return None;
    }
    // The person's own computer may have a key that ends its screen. Here, it would end the
    // desktop and lose their work.
    Some(keymap.replace("Terminate()", "NoAction()"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_can_only_name_files_of_xkb() {
        let keymap = with_layout("de(nodeadkeys)+ctrl(nocaps)").unwrap();
        assert!(keymap.contains("\"pc+de(nodeadkeys)+ctrl(nocaps)+inet(evdev)\""));
        for bad in [
            "",
            "../../etc/passwd",
            "us\" }; //",
            "us\n",
            &"us+".repeat(100),
        ] {
            assert_eq!(with_layout(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_keymap_can_not_read_files_or_end_the_desktop() {
        assert_eq!(checked("xkb_symbols { include \"/etc/passwd\" };"), None);
        assert_eq!(checked("INCLUDE \"evdev\""), None);
        assert_eq!(checked("a\0b"), None);
        let safe = checked("{ action= Terminate(); };").unwrap();
        assert_eq!(safe, "{ action= NoAction(); };");
    }
}
