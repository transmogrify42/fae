//! The typefaces that text was copied in, if this computer has them. Nothing is fetched, and nothing
//! similar takes the place of one that isn't there.

use egui::epaint::text::{FontInsert, FontPriority, FontTweak, InsertFontFamily, VariationCoords};
use egui::{Context, FontData, FontFamily};
use fontique::{Attributes, Collection, FontWeight, QueryFamily, QueryStatus, SourceCache};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

/// Each one stays in memory, and few people copy from more.
const MOST: usize = 24;
const WEIGHTS: [(f32, &str); 2] = [(450.0, "copied"), (680.0, "copied bold")];

#[derive(Default)]
pub struct Typefaces {
    /// Whether they are there. None while a thread looks.
    known: HashMap<String, Option<bool>>,
    looker: Option<(Sender<String>, Receiver<Found>)>,
}

struct Found {
    name: String,
    /// One for each weight. Empty if it isn't installed.
    fonts: Vec<FontData>,
}

impl Typefaces {
    /// The first of these that is installed. It can take a moment until it is there.
    pub fn find(&mut self, context: &Context, names: &[&str], is_bold: bool) -> Option<FontFamily> {
        self.hear(context);
        for name in names {
            match self.known.get(*name) {
                Some(Some(false)) => {}
                Some(Some(true)) => {
                    let family = family(name, WEIGHTS[usize::from(is_bold)].1);
                    // A new one works from the next frame on, and egui stops if it is used before.
                    let is_ready =
                        context.fonts(|fonts| fonts.definitions().families.contains_key(&family));
                    return is_ready.then_some(family);
                }
                Some(None) => return None,
                None => {
                    self.look(context, name);
                    return None;
                }
            }
        }
        None
    }

    fn look(&mut self, context: &Context, name: &str) {
        if self.known.len() >= MOST {
            return;
        }
        let (names, _) = self.looker.get_or_insert_with(|| {
            let (names, wanted) = channel();
            let (sender, found) = channel();
            let context = context.clone();
            // It ends with the window, because nobody asks then.
            let _ = thread::Builder::new()
                .name("typefaces".into())
                .spawn(move || look_for(&wanted, &sender, &context));
            (names, found)
        });
        // Without the thread, nothing comes, and the usual one stays.
        let _ = names.send(name.to_owned());
        self.known.insert(name.to_owned(), None);
    }

    fn hear(&mut self, context: &Context) {
        let found = self.looker.iter().flat_map(|(_, found)| found.try_iter());
        for Found { name, fonts } in found {
            self.known.insert(name.clone(), Some(!fonts.is_empty()));
            for (data, (_, weight)) in fonts.into_iter().zip(WEIGHTS) {
                let family = InsertFontFamily {
                    family: family(&name, weight),
                    priority: FontPriority::Highest,
                };
                context.add_font(FontInsert::new(
                    &format!("{weight} {name}"),
                    data,
                    vec![family],
                ));
            }
        }
    }
}

fn family(name: &str, weight: &str) -> FontFamily {
    FontFamily::Name(format!("{weight} {name}").into())
}

fn look_for(wanted: &Receiver<String>, sender: &Sender<Found>, context: &Context) {
    let mut fonts = Collection::new(Default::default());
    let mut files = SourceCache::new(Default::default());
    for name in wanted {
        let fonts = load(&mut fonts, &mut files, &name);
        if sender.send(Found { name, fonts }).is_err() {
            return;
        }
        context.request_repaint();
    }
}

fn load(fonts: &mut Collection, files: &mut SourceCache, name: &str) -> Vec<FontData> {
    let load = |(weight, _): (f32, &str)| {
        let mut query = fonts.query(files);
        query.set_families([QueryFamily::Named(name)]);
        query.set_attributes(Attributes {
            weight: FontWeight::new(weight),
            ..Attributes::default()
        });
        let mut found = None;
        query.matches_with(|font| {
            found = Some(font.clone());
            QueryStatus::Stop
        });
        let font = found?;
        let coords = font.synthesis.variation_settings().iter();
        let coords = coords.map(|(tag, value)| (tag.to_be_bytes(), *value));
        let data = FontData::from_blob(font.blob.into_raw_parts().0, font.index);
        Some(data.tweak(FontTweak {
            coords: VariationCoords::new(coords),
            ..FontTweak::default()
        }))
    };
    let all: Option<Vec<_>> = WEIGHTS.into_iter().map(load).collect();
    all.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_installed_is_found() {
        let mut fonts = Collection::new(Default::default());
        let mut files = SourceCache::new(Default::default());
        // Every computer has something else, and some of that can be too old to load.
        let names: Vec<_> = fonts.family_names().map(str::to_owned).collect();
        let mut loaded = names.iter().map(|name| load(&mut fonts, &mut files, name));
        assert!(names.is_empty() || loaded.any(|weights| weights.len() == 2));
        for name in ["No Such Typeface", "serif", "", "../../etc/passwd"] {
            assert!(load(&mut fonts, &mut files, name).is_empty(), "{name}");
        }
    }
}
