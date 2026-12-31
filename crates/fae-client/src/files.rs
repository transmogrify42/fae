//! The window with the desktop's files, drawn over the desktop, and what is on its way.

use crate::chat::{day, when};
use crate::courier::{News, State, Transfer, Wish};
use crate::session::Remote;
use crate::ui::{
    Colors, Icon, bold, button, card, cross, icon_button, menu, menu_item, ring, row, small_button,
};
use egui::{
    Align, Align2, Area, Color32, FontId, Frame, Id, Key, Label, Layout, Margin, Modal, Order,
    Popup, Rect, RichText, Role, ScrollArea, Sense, Stroke, TextWrapMode, Ui, WidgetInfo, pos2,
    vec2,
};
use fae_protocol::{Entry, FilesWanted, Folder, MayUseFiles, ToServer};
use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// How long to show that a file has arrived.
const DONE: Duration = Duration::from_secs(6);

const WIDTH: f32 = 656.0;
const HEIGHT: f32 = 560.0;
const ROW: f32 = 40.0;

/// Where the columns after the name start, from the right.
const CHANGED: f32 = 236.0;
const SIZE: f32 = 104.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Changed,
    Size,
}

pub struct Files {
    remote: Remote,
    courier: Sender<Wish>,
    may: MayUseFiles,
    /// The first folder that the desktop has shown.
    home: Option<String>,
    folder: Option<Folder<'static>>,
    column: Column,
    /// Those that arrived go away at this time.
    transfers: Vec<(Transfer, Option<Instant>)>,
    /// Someone drags files over the window.
    pub is_dropping: bool,
    pub is_open: bool,
}

/// What someone has done in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    Nothing,
    Closed,
    /// They want to choose what to upload.
    Upload(Choice),
    /// They want to choose where this file goes.
    Download {
        path: String,
        size: u64,
    },
}

/// What the system lets someone choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Files,
    Folders,
    /// Only macOS can offer both in one dialog.
    Both,
}

impl Files {
    pub fn new(remote: Remote, courier: Sender<Wish>) -> Self {
        Self {
            remote,
            courier,
            may: MayUseFiles::default(),
            home: None,
            folder: None,
            column: Column::Name,
            transfers: Vec::new(),
            is_dropping: false,
            is_open: false,
        }
    }

    pub fn is_allowed(&self) -> bool {
        self.may.send || self.may.get
    }

    fn list(&self, folder: &str) {
        let list = FilesWanted::List(folder);
        self.remote.send(ToServer::Files(list));
    }

    pub fn open(&mut self) {
        self.is_open = true;
        if self.may.get {
            // What is there may have changed.
            self.list(self.folder.as_ref().map_or("", |folder| &folder.path));
        } else {
            self.folder = None;
        }
    }

    pub fn hear(&mut self, news: News) {
        match news {
            News::MayUse(may) => self.may = may,
            News::Folder(mut folder) => {
                if folder.problem.is_empty() && self.home.is_none() {
                    self.home = Some(folder.path.clone().into_owned());
                }
                // Programs hide what starts with a dot, and so does this.
                (folder.entries).retain(|entry| !entry.name.starts_with('.'));
                self.folder = Some(folder);
                self.sort();
            }
            // The window opens it.
            News::Printed(_) => {}
            News::Transfer(transfer) => {
                let is_done = matches!(transfer.state, State::Done(_));
                let until = is_done.then(|| Instant::now() + DONE);
                if let State::Done(folder) = &transfer.state
                    && transfer.is_upload
                    && self.shown().is_some_and(|shown| shown.path == *folder)
                {
                    self.list(folder);
                }
                let same = |(one, _): &&mut (Transfer, _)| one.key == transfer.key;
                match self.transfers.iter_mut().find(same) {
                    Some(place) => *place = (transfer, until),
                    // Someone has stopped it already.
                    None if matches!(
                        transfer.state,
                        State::Going | State::Making(_) | State::Paused
                    ) => {}
                    None => self.transfers.push((transfer, until)),
                }
            }
        }
    }

    /// Folders go first. The newest and the largest are what people look for.
    fn sort(&mut self) {
        let Some(folder) = &mut self.folder else {
            return;
        };
        let name = |entry: &Entry| entry.name.to_lowercase();
        let column = self.column;
        folder.entries.sort_by_cached_key(|entry| {
            let by = match column {
                Column::Name => 0,
                Column::Changed => entry.changed,
                Column::Size => entry.size,
            };
            (!entry.is_folder, Reverse(by), name(entry))
        });
    }

    /// The folder that someone sees now, if they can.
    fn shown(&self) -> Option<&Folder<'static>> {
        let folder = self.folder.as_ref().filter(|_| self.is_open);
        folder.filter(|folder| folder.problem.is_empty())
    }

    /// Files and folders, to the folder that the window shows, or else to the one for downloads.
    pub fn upload(&self, files: Vec<PathBuf>) {
        if self.may.send && !files.is_empty() {
            let folder = self.shown().map(|folder| folder.path.clone().into_owned());
            let folder = folder.unwrap_or_default();
            self.wish(Wish::Upload {
                files,
                folder,
                back: self.courier.clone(),
            });
        }
    }

    pub fn wish(&self, wish: Wish) {
        // This only fails after the session has ended.
        let _ = self.courier.send(wish);
    }

    /// Whether there is something to see apart from the window.
    pub fn is_visible(&self) -> bool {
        !self.transfers.is_empty() || self.shows_target()
    }

    fn shows_target(&self) -> bool {
        self.is_dropping && self.may.send
    }

    /// Forgets what has arrived a while ago. Returns whether there was something.
    pub fn wait(&mut self) -> bool {
        let count = self.transfers.len();
        let now = Instant::now();
        (self.transfers).retain(|(_, until)| until.is_none_or(|until| until > now));
        self.transfers.len() != count
    }

    pub fn next(&self) -> Option<Instant> {
        self.transfers.iter().filter_map(|(_, until)| *until).min()
    }

    fn name_of(&self, folder: &str) -> String {
        let last = steps(folder, self.home.as_deref()).pop();
        last.map(|(name, _)| name).unwrap_or_default()
    }

    /// Draws what is on its way in a corner.
    pub fn draw_going(&mut self, context: &egui::Context, up: f32) {
        if self.is_open || self.transfers.is_empty() {
            return;
        }
        let area = Area::new(Id::unique("transfers"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0 - up));
        area.show(context, |ui| {
            let frame = card(Colors::of(context), 22).inner_margin(Margin::symmetric(18, 16));
            frame.show(ui, |ui| {
                ui.set_width(300.0);
                self.draw_transfers(ui, 224.0);
            });
        });
    }

    /// Draws what is on its way, and where files go that someone drags here.
    pub fn draw_over(&mut self, context: &egui::Context) {
        self.draw_going(context, 0.0);
        if self.shows_target() {
            let name = self.shown().map(|folder| self.name_of(&folder.path));
            let text = format!(
                "Drop to upload to {}",
                name.as_deref().unwrap_or("Downloads")
            );
            let colors = Colors::of(context);
            let layer = egui::LayerId::new(Order::Tooltip, Id::unique("target"));
            let painter = context.layer_painter(layer);
            let area = context.content_rect();
            painter.rect_filled(area, 0.0, colors.panel.gamma_multiply(0.88));
            let middle = Align2::CENTER_CENTER;
            painter.text(area.center(), middle, text, bold(26.0), colors.text);
        }
    }

    pub fn draw(&mut self, context: &egui::Context) -> Done {
        let colors = Colors::of(context);
        let screen = context.content_rect();
        let size = vec2(
            WIDTH.min(screen.width() - 80.0),
            HEIGHT.min(screen.height() - 80.0),
        );
        let shown = Modal::new(Id::unique("files"))
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(colors, 28).inner_margin(24))
            .show(context, |ui| {
                ui.set_width(size.x);
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                let mut done = Done::Nothing;
                row(ui, 32.0, |ui| {
                    ui.label(RichText::new("Files").font(bold(26.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if cross(ui, "Close", true).clicked() {
                            done = Done::Closed;
                        }
                    });
                });
                ui.add_space(16.0);
                row(ui, 36.0, |ui| {
                    if self.may.send {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(choice) = draw_upload(ui) {
                                done = Done::Upload(choice);
                            }
                            ui.add_space(8.0);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                self.draw_way(ui);
                            });
                        });
                    } else {
                        self.draw_way(ui);
                    }
                });
                ui.add_space(12.0);
                if self.may.get {
                    let count = self.transfers.len().min(2) as f32;
                    let below = if count > 0.0 {
                        count * 58.0 + 40.0
                    } else {
                        0.0
                    };
                    let wanted = self.draw_folder(ui, (size.y - 96.0 - below).max(120.0));
                    if let Some((path, size)) = wanted {
                        done = Done::Download { path, size };
                    }
                }
                if !self.transfers.is_empty() {
                    ui.add_space(12.0);
                    let frame = Frame::new()
                        .fill(colors.fill)
                        .corner_radius(16)
                        .inner_margin(Margin::symmetric(16, 14));
                    frame.show(ui, |ui| self.draw_transfers(ui, 116.0));
                }
                done
            });
        if shown.should_close() {
            Done::Closed
        } else {
            shown.inner
        }
    }

    /// The folders on the way to this one.
    fn draw_way(&mut self, ui: &mut Ui) {
        let colors = Colors::of(ui.ctx());
        if !self.may.get {
            ui.label("Choose files to upload to the Downloads folder.");
            return;
        }
        let Some(folder) = self
            .folder
            .as_ref()
            .filter(|folder| !folder.path.is_empty())
        else {
            return;
        };
        let path = folder.path.clone();
        let mut next = None;
        ui.add_enabled_ui(path != "/", |ui| {
            if icon_button(ui, Icon::Send, "Up one folder", 26.0).clicked() {
                next = Some(above(&path).to_owned());
            }
        });
        let way = ScrollArea::horizontal()
            .id_salt("way")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .stick_to_right(true);
        way.show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let steps = steps(&path, self.home.as_deref());
            let last = steps.len() - 1;
            for (index, (name, path)) in steps.into_iter().enumerate() {
                if index > 0 {
                    ui.label(RichText::new("/").color(colors.dim));
                }
                let (font, color) = if index == last {
                    (bold(15.0), colors.text)
                } else {
                    (FontId::proportional(15.0), colors.dim)
                };
                if quiet_button(ui, &name, font, color, 36.0).clicked() {
                    next = Some(path);
                }
            }
        });
        if let Some(next) = next {
            self.list(&next);
        }
    }

    /// Returns a file that someone wants to download, and its size.
    fn draw_folder(&mut self, ui: &mut Ui, height: f32) -> Option<(String, u64)> {
        let colors = Colors::of(ui.ctx());
        let had = self.column;
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        for (column, name, x) in [
            (Column::Name, "Name", line.left() - 10.0),
            (Column::Changed, "Modified", line.right() - CHANGED - 10.0),
            (Column::Size, "Size", line.right()),
        ] {
            let area = Rect::from_min_max(pos2(x, line.top()), line.max + vec2(10.0, 0.0));
            let (area, layout) = if column == Column::Size {
                let area = Rect::from_min_max(pos2(x - SIZE, line.top()), area.max);
                (area, Layout::right_to_left(Align::Center))
            } else {
                (area, Layout::left_to_right(Align::Center))
            };
            let (font, color) = if column == self.column {
                (bold(13.0), colors.text)
            } else {
                (FontId::proportional(13.0), colors.dim)
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(layout), |ui| {
                if quiet_button(ui, name, font, color, 28.0).clicked() {
                    self.column = column;
                }
            });
        }
        if self.column != had {
            self.sort();
        }
        let edge = Stroke::new(1.0, colors.fill_more);
        ui.painter().hline(line.x_range(), line.bottom(), edge);
        let height = height - 32.0;
        let Some(folder) = &self.folder else {
            ui.allocate_space(vec2(1.0, height));
            return None;
        };
        let note = match &*folder.problem {
            "" if folder.entries.is_empty() => "This folder is empty.",
            problem => problem,
        };
        if !note.is_empty() {
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui(size, |ui| {
                ui.set_min_size(size);
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    ui.label(RichText::new(note).color(colors.dim));
                });
            });
            return None;
        }
        let list = ScrollArea::vertical()
            // Another folder starts at its top.
            .id_salt(&folder.path)
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink(false);
        let mut next = None;
        list.show_rows(ui, ROW, folder.entries.len(), |ui, rows| {
            for entry in &folder.entries[rows] {
                if entry_row(ui, entry) {
                    let path = format!("{}/{}", folder.path.trim_end_matches('/'), entry.name);
                    next = Some((path, entry.is_folder, entry.size));
                }
            }
        });
        let (path, is_folder, size) = next?;
        if is_folder {
            self.list(&path);
            return None;
        }
        Some((path, size))
    }

    fn draw_transfers(&mut self, ui: &mut Ui, most: f32) {
        // What is happening now comes first.
        let place = |state: &State| match state {
            State::Going | State::Making(_) | State::Paused | State::Failed(_) => 0,
            State::Waiting => 1,
            State::Done(_) => 2,
        };
        let mut order: Vec<&Transfer> = self.transfers.iter().map(|(one, _)| one).collect();
        order.sort_by_key(|transfer| place(&transfer.state));
        let mut wish = None;
        let list = ScrollArea::vertical().max_height(most);
        list.show(ui, |ui| {
            for (index, transfer) in order.into_iter().enumerate() {
                if index > 0 {
                    ui.add_space(14.0);
                }
                let text = self.describe(transfer);
                ui.push_id(transfer.key, |ui| {
                    wish = transfer_row(ui, transfer, &text, self.may.pause).or(wish.take());
                });
            }
        });
        if let Some(wish) = wish {
            if let Wish::Stop(key) = wish {
                self.transfers.retain(|(transfer, _)| transfer.key != key);
            }
            self.wish(wish);
        }
    }

    fn describe(&self, transfer: &Transfer) -> String {
        let much = |what| {
            let (bytes, all) = (size(transfer.bytes), size(transfer.size));
            format!("{what}, {bytes} of {all}")
        };
        match &transfer.state {
            State::Waiting => "Waiting".into(),
            State::Going if transfer.is_upload => much("Uploading"),
            State::Going => much("Downloading"),
            State::Making(percent) => format!("Making the video, {percent}%"),
            State::Paused => much("Paused"),
            State::Done(_) if transfer.is_print => "Ready to print".into(),
            State::Done(folder) if transfer.is_upload => {
                format!("Uploaded to {}", self.name_of(folder))
            }
            State::Done(folder) => {
                let folder = PathBuf::from(folder);
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                format!("Saved in {}", name.display())
            }
            State::Failed(reason) => reason.clone(),
        }
    }
}

/// Returns what someone wants to choose from.
fn draw_upload(ui: &mut Ui) -> Option<Choice> {
    let upload = button(ui, "Upload", true, vec2(0.0, 36.0));
    if cfg!(target_os = "macos") {
        return upload.clicked().then_some(Choice::Both);
    }
    let is_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&upload));
    if is_open && ui.input(|input| input.key_pressed(Key::Escape)) {
        // Whoever closes the menu with the keyboard goes on from its button.
        upload.request_focus();
        ui.ctx().request_repaint();
    }
    let shown = menu(&upload).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let files = menu_item(ui, Icon::File, "Files", None).clicked();
        let folder = menu_item(ui, Icon::Folder, "Folder", None).clicked();
        (files.then_some(Choice::Files)).or(folder.then_some(Choice::Folders))
    });
    shown.and_then(|shown| shown.inner)
}

/// Only its text, until the mouse is there.
fn quiet_button(
    ui: &mut Ui,
    text: &str,
    font: FontId,
    color: Color32,
    height: f32,
) -> egui::Response {
    let colors = Colors::of(ui.ctx());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = vec2(galley.size().x + 20.0, height);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    if response.hovered() {
        ui.painter().rect_filled(area, 12.0, colors.fill);
    }
    let place = area.center() - galley.size() / 2.0;
    ui.painter().galley(place, galley, color);
    ring(ui, &response, 12.0);
    response
}

/// Returns whether someone wants to open or download it.
fn entry_row(ui: &mut Ui, entry: &Entry) -> bool {
    let colors = Colors::of(ui.ctx());
    let size_of_row = vec2(ui.available_width(), ROW);
    let (area, response) = ui.allocate_exact_size(size_of_row, Sense::click());
    response.widget_info(|| {
        let label = if entry.is_folder {
            entry.name.to_string()
        } else {
            format!("Download {}", entry.name)
        };
        WidgetInfo::labeled(Role::Button, true, label)
    });
    let painter = ui.painter();
    let is_pointed = response.hovered() || response.has_focus();
    if is_pointed {
        painter.rect_filled(area, 10.0, colors.fill);
    }
    let y = area.center().y;
    let (icon, color) = if entry.is_folder {
        (Icon::Folder, colors.text)
    } else {
        (Icon::File, colors.dim)
    };
    let middle = pos2(area.left() + 18.0, y);
    icon.paint(painter, middle, 20.0, Stroke::new(1.5, color));
    if is_pointed && !entry.is_folder {
        let middle = pos2(area.right() - CHANGED - 36.0, y);
        Icon::Save.paint(painter, middle, 20.0, Stroke::new(1.5, colors.text));
    }
    let left = area.left() + 40.0;
    let room = area.right() - CHANGED - 60.0 - left;
    let mut job = egui::text::LayoutJob::simple_singleline(
        entry.name.to_string(),
        FontId::proportional(15.0),
        colors.text,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let name = painter.layout_job(job);
    painter.galley(pos2(left, y - name.size().y / 2.0), name, colors.text);
    let dim = |x: f32, how: Align2, text: String| {
        let font = FontId::proportional(15.0);
        painter.text(pos2(x, y), how, text, font, colors.dim);
    };
    let changed = day(entry.changed).unwrap_or_else(|| when(entry.changed));
    dim(area.right() - CHANGED - 10.0, Align2::LEFT_CENTER, changed);
    if !entry.is_folder {
        dim(area.right() - 10.0, Align2::RIGHT_CENTER, size(entry.size));
    }
    response.clicked()
}

/// Returns what someone wants to happen with it.
fn transfer_row(ui: &mut Ui, transfer: &Transfer, text: &str, can_pause: bool) -> Option<Wish> {
    let colors = Colors::of(ui.ctx());
    ui.spacing_mut().item_spacing.y = 0.0;
    let is_problem = matches!(transfer.state, State::Failed(_));
    let color = if is_problem { colors.text } else { colors.dim };
    let font = FontId::proportional(13.0);
    let pause = match transfer.state {
        State::Going if can_pause && !transfer.is_print => {
            Some((Icon::Pause, "Pause", Wish::Pause(transfer.key)))
        }
        State::Paused => Some((Icon::Play, "Resume", Wish::Resume(transfer.key))),
        _ => None,
    };
    let width = ui.available_width() - if pause.is_some() { 68.0 } else { 40.0 };
    // Everything else is short.
    let text_now = (ui.painter()).layout(text.to_owned(), font, color, width);
    let wish = row(ui, 20.0 + text_now.size().y.max(18.0), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let is_going = matches!(
                transfer.state,
                State::Going | State::Making(_) | State::Waiting | State::Paused
            );
            let label = if is_going { "Cancel" } else { "Dismiss" };
            let is_gone = cross(ui, label, true).clicked();
            let mut wish = is_gone.then_some(Wish::Stop(transfer.key));
            if let Some((icon, label, changes)) = pause
                && small_button(ui, icon, label).clicked()
            {
                wish = Some(changes);
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                ui.add(Label::new(RichText::new(&transfer.name).font(bold(15.0))));
                ui.label(text_now);
            });
            wish
        })
        .inner
    });
    let share = match transfer.state {
        State::Making(percent) => Some(f32::from(percent) / 100.0),
        State::Going | State::Paused => Some(transfer.bytes as f32 / transfer.size.max(1) as f32),
        _ => None,
    };
    if let Some(share) = share {
        ui.add_space(6.0);
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, text));
        ui.painter().rect_filled(area, 2.0, colors.fill_more);
        let done = area.with_max_x(area.left() + area.width() * share);
        let is_going = transfer.state != State::Paused;
        let color = if is_going { colors.text } else { colors.dim };
        ui.painter().rect_filled(done, 2.0, color);
    }
    wish
}

pub fn size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["", "kB", "MB", "GB"] {
        if size < 1000.0 {
            return match unit {
                "" if bytes == 1 => "1 byte".into(),
                "" => format!("{bytes} bytes"),
                // 60.0 is just 60.
                _ => format!("{} {unit}", (size * 10.0).round() / 10.0),
            };
        }
        size /= 1000.0;
    }
    format!("{} TB", (size * 10.0).round() / 10.0)
}

/// The folder that this one is in. Paths in the desktop have slashes, whatever system this is.
fn above(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((above, _)) if !above.is_empty() => above,
        _ => "/",
    }
}

/// The names of the folders on the way to this one and where they are, from the home folder if
/// it is in there.
fn steps(path: &str, home: Option<&str>) -> Vec<(String, String)> {
    let inside = home.and_then(|home| {
        let rest = path.strip_prefix(home)?;
        (rest.is_empty() || rest.starts_with('/')).then_some((home, rest))
    });
    let (mut way, rest, first) = match inside {
        Some((home, rest)) => (home.to_owned(), rest, ("Home".into(), home.to_owned())),
        None => (String::new(), path, ("Computer".into(), "/".to_owned())),
    };
    let names = rest.split('/').filter(|name| !name.is_empty());
    let after = names.map(|name| {
        way = format!("{way}/{name}");
        (name.to_owned(), way.clone())
    });
    std::iter::once(first).chain(after).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_starts_at_home_if_it_can() {
        let paths = |path: &str| -> Vec<String> {
            let steps = steps(path, Some("/home/ann"));
            steps.into_iter().map(|(_, path)| path).collect()
        };
        assert_eq!(paths("/home/ann/work"), ["/home/ann", "/home/ann/work"]);
        assert_eq!(paths("/home/anna"), ["/", "/home", "/home/anna"]);
        assert_eq!(paths("/"), ["/"]);
        assert_eq!(steps("/home/ann", Some("/home/ann"))[0].0, "Home");
        assert_eq!(above("/home/ann"), "/home");
        assert_eq!(above("/home"), "/");
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(41_234_567), "41.2 MB");
        assert_eq!(size(60_000_000), "60 MB");
        assert_eq!(size(3_000_000_000_000), "3 TB");
    }
}
