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
| Channels between programs | Yes | Untested | Untested | No | No | No |

The first three columns are Fae's own client. On Linux it ran on X11. On Wayland, only the picture, keyboard, mouse
and several monitors were tried, and dropping files can't work there yet. Chromium was version 159, and Firefox was
153 ESR.

# What works on which host

A host is the computer with the desktop. The desktops that Fae makes itself are on Linux only. The other
columns are desktops that are already open on a computer.

| Feature | Fae's own | X11 | Wayland | Windows | macOS |
| --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Yes | Yes | Yes, in Wine | Untested |
| Several monitors | Yes | Untested | Yes | Untested | Untested |
| Sound | Yes | Yes | Yes | Untested | macOS 14.6 or later, untested |
| Copy and paste | Yes | Yes | Yes | Yes, in Wine | Untested |
| Upload and download files | Yes | Yes | Yes | Yes, in Wine | Untested |
| Typing with your own layout | Yes | Yes | Some characters missing | Browsers only | Browsers only, untested |
| Video from the GPU | NVIDIA | NVIDIA, untested | NVIDIA, untested | No | No |
| The monitor is dark and locks afterwards | No monitor | Yes | No | No | No |
| Microphone, camera and other devices | Yes | No | No | No | No |
| Printing | Yes | No | No | No | No |
| Single apps | Yes | No | No | No | No |
| Many people on one computer | Yes | No | No | No | No |

On Windows and macOS, Fae is a normal program of whoever is signed in. It can't see or unlock the lock screen.
Windows doesn't let it use the windows of administrators, or their questions.
