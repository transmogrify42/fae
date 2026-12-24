//! Finds out what kind of page someone sees in a web browser, from the words on it. Each word has
//! a place in a table of meanings, and what the whole page means is the middle of them. The kind
//! whose description is nearest to that wins, but only if no other one is almost as near.

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// How many numbers there are for each word.
const SIZE: usize = 128;

/// The first ones in the table aren't words.
const NO_WORDS: usize = 5;

/// How much nearer the first kind has to be than the second one. No answer is better than a wrong
/// one: `docs/PLAN.md` says how often it is right.
const LEAD: f32 = 0.08;

/// A longer word isn't one.
const LONGEST: usize = 40;

/// What people call each kind, and words that are often on such a page. A kind is what a page is for
/// and not its topic. An encyclopedia is reference, also with an article about a film.
const KINDS: [(&str, &str); 29] = [
    ("Email", "email inbox, messages, reply, sent, drafts"),
    (
        "Calendar",
        "calendar, week, month, events, appointments, meetings schedule",
    ),
    (
        "Chat",
        "chat messages, channels, video call, meeting participants",
    ),
    (
        "Development",
        "programming, source code, pull request, build pipeline, server console, API documentation",
    ),
    (
        "Documents",
        "document editor, spreadsheet, slides, pages, notes, PDF, files",
    ),
    (
        "Tasks",
        "task board, tickets, issues, to do, assignee, priority",
    ),
    (
        "Graphics",
        "design tool, layers, drawing, photo editor, prototype",
    ),
    (
        "Reference",
        "encyclopedia article, dictionary, translation, definition, scientific paper",
    ),
    ("Search", "search engine results"),
    ("News", "news articles, headlines, breaking news, opinion"),
    (
        "Sound and video",
        "watch videos, listen to music, playlist, episodes, live stream",
    ),
    (
        "Social",
        "social network feed, posts, followers, likes, comments",
    ),
    (
        "Shopping",
        "online shop, add to cart, price, delivery, customer reviews",
    ),
    (
        "Banking",
        "bank account, balance, transfer, payments, transactions",
    ),
    (
        "Travel",
        "travel, maps, directions, trains, flights, hotels, booking",
    ),
    ("Education", "online course, lesson, quiz, assignments"),
    ("Games", "play a game, score, puzzle"),
    (
        "AI assistants",
        "AI assistant chat, new chat, ask anything, can make mistakes",
    ),
    // Most pages are none of these.
    ("", "company website, about us, our services, contact us"),
    ("", "restaurant menu, opening hours, reservations"),
    ("", "sign in, password, create account"),
    (
        "",
        "this domain is for sale, website suspended, error, not found",
    ),
    ("", "organization, charity, donate, members, events"),
    ("", "blog, personal home page, recipes, tips"),
    ("", "school, university, students, admissions, research"),
    ("", "doctor, health, clinic, patients"),
    (
        "",
        "software product, features, pricing, free trial, customers",
    ),
    ("", "betting, casino, football results"),
    ("", "sports club, team, tickets, fans"),
];

pub struct Pages {
    words: HashMap<&'static str, usize>,
    kinds: Vec<(&'static str, Meaning)>,
}

type Meaning = [f32; SIZE];

impl Default for Pages {
    fn default() -> Self {
        let words = include_str!("../models/words.txt").split('\n');
        let words = words.enumerate().skip(NO_WORDS);
        let mut pages = Self {
            words: words.map(|(number, word)| (word, number)).collect(),
            kinds: Vec::new(),
        };
        let kinds = KINDS.iter();
        pages.kinds = kinds
            .map(|(kind, about)| (*kind, pages.meaning([*about])))
            .collect();
        pages
    }
}

impl Pages {
    /// `texts` are the title and the lines on the page. None if it isn't sure.
    pub fn kind<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
        let page = self.meaning(texts);
        let near = |meaning: &Meaning| meaning.iter().zip(page).map(|(a, b)| a * b).sum::<f32>();
        let kinds = self.kinds.iter();
        let mut kinds: Vec<_> = kinds.map(|(kind, about)| (near(about), *kind)).collect();
        kinds.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (best, kind) = kinds[0];
        (!kind.is_empty() && best - kinds[1].0 >= LEAD).then_some(kind)
    }

    /// As long as one, or zero without any word.
    fn meaning<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Meaning {
        let table = include_bytes!("../models/meanings.bin");
        let mut sum = [0.0; SIZE];
        for number in texts.into_iter().flat_map(|text| self.numbers(text)) {
            let meaning = &table[number * SIZE..][..SIZE];
            for (sum, one) in sum.iter_mut().zip(meaning) {
                *sum += f32::from(one.cast_signed());
            }
        }
        let length = sum.iter().map(|one| one * one).sum::<f32>().sqrt();
        sum.map(|one| if length > 0.0 { one / length } else { 0.0 })
    }

    fn numbers(&self, text: &str) -> Vec<usize> {
        let mut numbers = Vec::new();
        let letters = text.nfd().filter(|letter| !is_combining_mark(*letter));
        let mut word = String::new();
        for letter in letters.flat_map(char::to_lowercase).chain([' ']) {
            if letter.is_alphanumeric() && !stands_alone(letter) {
                word.push(letter);
                continue;
            }
            self.add_parts(&word, &mut numbers);
            word.clear();
            let own = self.words.get(letter.encode_utf8(&mut [0; 4]) as &str);
            numbers.extend(own);
        }
        numbers
    }

    /// The longest parts that the table has. If one of them is missing, the word says nothing.
    fn add_parts(&self, word: &str, numbers: &mut Vec<usize>) {
        if word.len() > LONGEST {
            return;
        }
        let known = numbers.len();
        let mut rest = word.to_owned();
        let mut start = 0;
        while rest.len() > start {
            let ends = rest
                .char_indices()
                .map(|(at, letter)| at + letter.len_utf8());
            let ends: Vec<_> = ends.filter(|end| *end > start).collect();
            let part = |end: &usize| Some((*end, *self.words.get(&rest[..*end])?));
            let Some((end, number)) = ends.iter().rev().find_map(part) else {
                numbers.truncate(known);
                return;
            };
            numbers.push(number);
            // The table has the later parts of a word with this in front.
            rest = format!("##{}", &rest[end..]);
            start = 2;
        }
    }
}

/// Chinese and Japanese have no spaces between words.
fn stands_alone(letter: char) -> bool {
    matches!(letter, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_have_the_same_parts_as_where_the_table_is_from() {
        let pages = Pages::default();
        let words = include_str!("../models/words.txt").split('\n');
        let words: Vec<_> = words.collect();
        let parts = |text| -> Vec<_> {
            let numbers = pages.numbers(text).into_iter();
            numbers.map(|number| words[number]).collect()
        };
        assert_eq!(
            parts("Pull Requests #812"),
            ["pull", "requests", "#", "81", "##2"]
        );
        assert_eq!(
            parts("Entwürfe, 日本"),
            ["en", "##t", "##wu", "##rf", "##e", ",", "日", "本"]
        );
    }

    #[test]
    fn only_clear_pages_have_a_kind() {
        let pages = Pages::default();
        let mail = ["Inbox (14) - Mail", "Compose", "Starred", "Sent", "Drafts"];
        assert_eq!(pages.kind(mail), Some("Email"));
        let code = ["Pull requests - fae", "Code", "Issues", "Actions", "Merge"];
        assert_eq!(pages.kind(code), Some("Development"));
        assert_eq!(pages.kind(["New Tab"]), None);
        assert_eq!(pages.kind([]), None);
    }
}
