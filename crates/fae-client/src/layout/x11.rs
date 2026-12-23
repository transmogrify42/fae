use super::Known;
use super::linux::{Error, Layout, pick};
use x11rb::connection::Connection;
use x11rb::protocol::xkb::{
    ConnectionExt as _, EventType, ID, MapPart, NameDetail, SelectEventsAux,
    SelectEventsAuxStateNotify, StatePart,
};
use x11rb::protocol::xproto::ConnectionExt as _;

/// Runs until the connection ends.
pub fn watch(layout: &Layout) -> Result<(), Error> {
    let (x11, _) = x11rb::connect(None)?;
    x11.xkb_use_extension(1, 0)?.reply()?;
    let keyboard = ID::USE_CORE_KBD.into();
    let new_keymap = EventType::NEW_KEYBOARD_NOTIFY | EventType::NAMES_NOTIFY;
    let new_group = SelectEventsAuxStateNotify {
        affect_state: StatePart::GROUP_STATE,
        state_details: StatePart::GROUP_STATE,
    };
    x11.xkb_select_events(
        keyboard,
        EventType::from(0u16),
        new_keymap,
        MapPart::from(0u16),
        MapPart::from(0u16),
        &SelectEventsAux::new().state_notify(new_group),
    )?
    .check()?;
    loop {
        let names = x11.xkb_get_names(keyboard, NameDetail::SYMBOLS)?.reply()?;
        let group = x11.xkb_get_state(keyboard)?.reply()?.group;
        if let Some(name) = names.value_list.symbols_name {
            let name = x11.get_atom_name(name)?.reply()?.name;
            let name = pick(&String::from_utf8_lossy(&name), u8::from(group).into());
            layout.set(name.map(Known::Name));
        }
        x11.wait_for_event()?;
        // One change can have several events.
        while x11.poll_for_event()?.is_some() {}
    }
}
