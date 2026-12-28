//! Shows a desktop on all of this computer's monitors, with a window on each.

use crate::capture;
use crate::pen::Pen;
use crate::people::People;
use crate::picture::{Area, Painter};
use crate::shortcuts::Shortcuts;
use crate::ui::{Layer, plain_context};
use crate::window::attributes;
use fae_protocol::Monitor;
use std::sync::Arc;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window};

/// One of this computer's monitors.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    /// How far it is from the left and from the top, and its size, all as this computer counts.
    at: [f64; 2],
    size: [f64; 2],
    /// How many of these there are for each unit that apps use.
    scale: f64,
    /// Its size in those units.
    units: [f64; 2],
}

/// Where each of them is in a desktop that is on all of them, in the same order.
fn arrange(places: &[Place]) -> Vec<Monitor> {
    // Video needs even numbers.
    let even = |number: f64| number.clamp(0.0, 8192.0) as u16 & !1;
    let mut monitors = vec![[0; 2]; places.len()];
    for side in [0, 1] {
        let start = places.iter().map(|place| place.at[side]);
        let start = start.fold(f64::MAX, f64::min);
        let mut order: Vec<_> = (0..places.len()).collect();
        order.sort_by(|one, other| places[*one].at[side].total_cmp(&places[*other].at[side]));
        for index in order {
            let place = &places[index];
            // Units can differ between monitors. So those that touch have to be put together.
            let before = places.iter().enumerate().filter(|(_, other)| {
                let ends = |one: &Place, side: usize| one.at[side] + one.size[side];
                let across = 1 - side;
                let are_level = other.at[across] + 1.0 < ends(place, across)
                    && place.at[across] + 1.0 < ends(other, across);
                are_level && ends(other, side) <= place.at[side] + 1.0
            });
            let ends = before.map(|(other, there)| monitors[other][side] + even(there.units[side]));
            monitors[index][side] = ends
                .max()
                .unwrap_or_else(|| even((place.at[side] - start) / place.scale));
        }
    }
    let monitors = monitors.into_iter().zip(places);
    let monitors = monitors.map(|([x, y], place)| Monitor {
        x,
        y,
        width: even(place.units[0]),
        height: even(place.units[1]),
    });
    monitors.collect()
}

/// This computer's monitors, from left to right.
#[derive(Default, PartialEq)]
pub struct Monitors {
    all: Vec<MonitorHandle>,
    places: Vec<Place>,
}

impl Monitors {
    pub fn find(events: &ActiveEventLoop) -> Self {
        let mut all: Vec<_> = events
            .available_monitors()
            .map(|monitor| (place(&monitor, counts_units(events)), monitor))
            .collect();
        all.sort_by(|(one, _), (other, _)| one.at.partial_cmp(&other.at).expect("never NaN"));
        // Two that show the same are one.
        all.dedup_by(|(one, _), (other, _)| one.at == other.at);
        let (places, all) = all.into_iter().unzip();
        Self { all, places }
    }

    pub fn are_several(&self) -> bool {
        self.all.len() > 1
    }

    /// How the desktop should be arranged for them. Windows know the size of their monitor best.
    /// `taken` of the main one is for something else.
    pub fn wanted(&self, main: &Window, taken: [f32; 2], beside: &[Beside]) -> Vec<Monitor> {
        let mut places = self.places.clone();
        let windows = beside.iter().map(|beside| (&*beside.window, [0.0; 2]));
        for (window, taken) in windows.chain([(main, taken)]) {
            let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
            if let Some(index) = self.of(window) {
                places[index].units = [
                    size.width - f64::from(taken[0]),
                    size.height - f64::from(taken[1]),
                ];
            }
        }
        arrange(&places)
    }

    /// Which of them this window is on.
    fn of(&self, window: &Window) -> Option<usize> {
        let monitor = window.current_monitor()?;
        self.all.iter().position(|one| *one == monitor)
    }
}

/// Whether this computer counts in the units that apps use, and not in pixels.
pub fn counts_units(events: &ActiveEventLoop) -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        events.is_wayland()
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = events;
        cfg!(target_os = "macos")
    }
}

fn place(monitor: &MonitorHandle, counts_units: bool) -> Place {
    let (at, size) = (monitor.position(), monitor.size());
    let scale = monitor.scale_factor();
    let [at, size] = [
        [f64::from(at.x), f64::from(at.y)],
        [f64::from(size.width), f64::from(size.height)],
    ];
    let units = size.map(|side| side / scale);
    if counts_units {
        Place {
            at: at.map(|side| side / scale),
            size: units,
            scale: 1.0,
            units,
        }
    } else {
        Place {
            at,
            size,
            scale,
            units,
        }
    }
}

/// A window on another monitor than the main one.
pub struct Beside {
    // This has to go before the window does.
    pub shortcuts: Shortcuts,
    pub window: Arc<Window>,
    painter: Painter,
    context: egui::Context,
    part: Monitor,
}

impl Beside {
    fn open(
        events: &ActiveEventLoop,
        main: &Painter,
        title: &str,
        monitor: MonitorHandle,
        part: Monitor,
        blocks_capture: bool,
    ) -> Result<Self, String> {
        let options = attributes(title)
            .with_inner_size(monitor.size())
            .with_position(monitor.position())
            .with_fullscreen(Some(Fullscreen::Borderless(Some(monitor))))
            .with_visible(false);
        let window = events
            .create_window(options)
            .map_err(|reason| format!("Can't open another window: {reason}"))?;
        window.set_ime_allowed(true);
        capture::block(&window, blocks_capture)?;
        let window = Arc::new(window);
        let mut painter = main.beside(Arc::clone(&window))?;
        painter.set_part(Some(part));
        window.set_visible(true);
        Ok(Self {
            shortcuts: Shortcuts::default(),
            window,
            painter,
            context: plain_context(),
            part,
        })
    }

    pub fn resize(&mut self) {
        self.painter.resize(self.window.inner_size());
        self.window.request_redraw();
    }

    /// Where a place in this window is in the main one, which shows another part of the desktop.
    pub fn in_main(&self, at: PhysicalPosition<f64>, main: Area) -> PhysicalPosition<f64> {
        let Some(area) = self.painter.area() else {
            return at;
        };
        let [here_x, here_y, width, height] =
            [area.x, area.y, area.width, area.height].map(f64::from);
        PhysicalPosition::new(
            f64::from(main.x) + (at.x - here_x) / width * f64::from(main.width),
            f64::from(main.y) + (at.y - here_y) / height * f64::from(main.height),
        )
    }

    /// Shows the same as the main window, but the part that belongs here.
    pub fn paint(&mut self, main: &mut Painter, pen: &Pen, people: &People) {
        self.painter.share(main);
        let scale = self.window.scale_factor() as f32;
        let area = self.painter.area();
        let shown = area.map(|area| pen.over_desktop(area, scale));
        let strokes = shown.map_or(Vec::new(), |(overlay, view)| overlay.strokes(view));
        let size = self.window.inner_size().to_logical(f64::from(scale));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size.width, size.height),
            )),
            ..Default::default()
        };
        self.context.set_pixels_per_point(scale);
        let output = self.context.run_ui(input, |ui| {
            if let Some((overlay, view)) = shown {
                overlay.paint_texts(ui.painter(), view);
                overlay.paint_pointers(ui.painter(), view, people);
            }
        });
        let mut layer = Layer {
            panes: Vec::new(),
            shapes: (self.context).tessellate(output.shapes, output.pixels_per_point),
            textures: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        };
        let (window, painter) = (&self.window, &mut self.painter);
        if painter.paint_with(window, &strokes, true, Some(&mut layer)) {
            window.request_redraw();
        }
    }
}

/// Opens and closes windows until there is one for each part of the desktop. `parts` is empty if
/// one window should show everything.
pub fn spread(
    events: &ActiveEventLoop,
    monitors: &Monitors,
    parts: &[Monitor],
    (main, painter): (&Window, &mut Painter),
    beside: &mut Vec<Beside>,
    blocks_capture: bool,
) -> Result<(), String> {
    let is_possible = parts.len() > 1 && monitors.all.len() >= parts.len();
    let place = monitors.of(main).filter(|_| is_possible);
    let Some(place) = place else {
        painter.set_part(None);
        beside.clear();
        return Ok(());
    };
    // With more monitors than parts, the main window's one is among those that show some.
    let mut shows: Vec<usize> = (0..parts.len()).collect();
    if place >= parts.len() {
        shows[parts.len() - 1] = place;
    }
    let mut wanted = Vec::new();
    for (monitor, part) in shows.into_iter().zip(parts) {
        if monitor == place {
            painter.set_part(Some(*part));
        } else {
            wanted.push((&monitors.all[monitor], *part));
        }
    }
    beside.retain_mut(|there| {
        let monitor = there.window.current_monitor();
        let index = (wanted.iter()).position(|(wanted, _)| Some(*wanted) == monitor.as_ref());
        let Some(index) = index else { return false };
        there.part = wanted.swap_remove(index).1;
        there.painter.set_part(Some(there.part));
        there.window.request_redraw();
        true
    });
    for (monitor, part) in wanted {
        let (monitor, title) = (monitor.clone(), main.title());
        let opened = Beside::open(events, painter, &title, monitor, part, blocks_capture)?;
        beside.push(opened);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(at: [f64; 2], size: [f64; 2], scale: f64) -> Place {
        Place {
            at,
            size,
            scale,
            units: size.map(|side| side / scale),
        }
    }

    fn arranged(places: &[Place]) -> Vec<[u16; 4]> {
        let monitors = arrange(places).into_iter();
        let monitors = monitors.map(|one| [one.x, one.y, one.width, one.height]);
        monitors.collect()
    }

    #[test]
    fn monitors_lie_as_they_do_here() {
        let left = place([-1920.0, 200.0], [1920.0, 1080.0], 1.0);
        let right = place([0.0, 0.0], [1080.0, 1920.0], 1.0);
        let wanted = [[0, 200, 1920, 1080], [1920, 0, 1080, 1920]];
        assert_eq!(arranged(&[left, right]), wanted);
    }

    #[test]
    fn monitors_with_other_units_still_touch() {
        // One with four times as many pixels, with one below and one to the right.
        let large = place([0.0, 0.0], [3840.0, 2160.0], 2.0);
        let right = place([3840.0, 540.0], [1920.0, 1080.0], 1.0);
        let below = place([960.0, 2160.0], [1920.0, 1080.0], 1.0);
        let wanted = [
            [0, 0, 1920, 1080],
            [1920, 540, 1920, 1080],
            [960, 1080, 1920, 1080],
        ];
        assert_eq!(arranged(&[large, right, below]), wanted);
    }

    #[test]
    fn sizes_are_even() {
        let odd = place([0.0, 0.0], [2560.0, 1600.0], 1.5);
        let next = place([2560.0, 0.0], [2560.0, 1600.0], 1.5);
        let wanted = [[0, 0, 1706, 1066], [1706, 0, 1706, 1066]];
        assert_eq!(arranged(&[odd, next]), wanted);
    }
}
