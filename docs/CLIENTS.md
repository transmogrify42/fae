# What works in which client

From real runs on one Linux computer, up to Phase 8. Devices were made up in software, because no
real ones were at hand. `docs/PLAN.md` says how each was tested, and its limits.

- **Yes**: it was run and works.
- **Untested**: it is built, but nobody has run it there.
- **No**: it can't work there, or isn't built.

| Feature | Linux | macOS | Windows | Chromium | Firefox | Safari |
| --- | --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Untested | Untested | Yes | Yes | Untested |
| Sound | Yes | Untested | Untested | Yes | Yes | Untested |
| Microphone | Yes | Untested | Untested | Yes | Yes | Untested |
| Camera | Yes | Untested | Untested | Yes | Yes | Untested |
| Copy and paste text | Yes | Untested | Untested | Yes | Yes | Untested |
| Copy and paste rich text and images | Yes | Untested | Untested | Yes | Untested | Untested |
| Upload and download files | Yes | Untested | Untested | Yes | Yes | Untested |
| Drop files on the desktop | Untested | Untested | Untested | Yes | Untested | Untested |
| Printing | Yes | Untested | Untested | Yes | Untested | Untested |
| Touch | Yes | No | Untested | Yes | Untested | Untested |
| Single apps with their title, size and closing | Yes | Untested | Untested | Title and icon | Untested | Untested |
| A code for another device | Yes | Untested | Untested | Yes | Untested | Untested |
| All monitors in full screen | Yes | Untested | Untested | No | No | No |
| Keyboard and zoom for phones and tablets | No | No | No | Yes, emulated | Untested | Untested |
| Pens, with pressure | No | No | No | Yes | Untested | Untested |
| Gamepads | Yes | Untested | Untested | Yes | Untested | Untested |
| 3D mice | Yes | Untested | Untested | No | No | No |
| Smart cards | Yes | Untested | Untested | No | No | No |
| Security keys | Yes | Untested | Administrators only, untested | No | No | No |
| Serial ports | Yes | Untested | Untested | No | No | No |
| USB devices | Yes | Untested | Untested | No | No | No |

The first three columns are Fae's own client. On Linux it ran on X11. On Wayland, only the picture, keyboard, mouse
and several monitors were tried, and dropping files can't work there yet. Chromium was version 159, and Firefox was
153 ESR.
