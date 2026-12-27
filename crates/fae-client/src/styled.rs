//! Text with a look, for a field in which someone changes it.

use egui::text::CharIndex;
use egui::{FontFamily, TextBuffer};
use fae_clippings::{Block, Look, Rich, Run, typefaces_of};
use std::cell::{Ref, RefCell};
use std::ops::Range;
use std::rc::Rc;

/// Bold, italic, underlined and struck through.
pub type Style = [bool; 4];

/// What one letter looks like.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mark {
    pub style: Style,
    /// All letters of a line have the same one, and the end of the line too.
    pub look: Look,
    /// Which one in `kept` belongs to this letter, and to its line.
    pub dress: usize,
    pub block: usize,
}

/// What nobody can change here, but the app gets back: CSS, and where a link leads to.
type Dress = (String, String);

pub struct Styled {
    text: String,
    /// One for each letter. The field only shows the text to whoever lays it out, who has these too.
    marks: Rc<RefCell<Vec<Mark>>>,
    is_code: bool,
    /// The first one is empty.
    kept: Vec<Dress>,
    /// What someone has just chosen for the next letter, and where that would be.
    next: Option<(usize, Style)>,
}

impl Styled {
    pub fn new(rich: &Rich) -> Self {
        let mut new = Self {
            text: String::new(),
            marks: Rc::default(),
            is_code: rich.is_code,
            kept: vec![Dress::default()],
            next: None,
        };
        let mut line = Mark::default();
        for (index, block) in rich.blocks.iter().enumerate() {
            if index > 0 {
                new.push("\n", line);
            }
            line = Mark {
                look: block.look,
                block: new.keep(&block.css, ""),
                ..Mark::default()
            };
            for (index, cell) in block.cells.iter().enumerate() {
                if index > 0 {
                    new.push("\t", line);
                }
                for run in cell {
                    let mark = Mark {
                        style: [run.bold, run.italic, run.underline, run.strike],
                        dress: new.keep(&run.css, &run.link),
                        ..line
                    };
                    new.push(&run.text, mark);
                }
            }
        }
        new
    }

    fn keep(&mut self, css: &str, link: &str) -> usize {
        let same = |kept: &Dress| kept.0 == css && kept.1 == link;
        self.kept.iter().position(same).unwrap_or_else(|| {
            self.kept.push((css.into(), link.into()));
            self.kept.len() - 1
        })
    }

    fn push(&mut self, text: &str, mark: Mark) {
        self.text += text;
        self.marks.borrow_mut().extend(text.chars().map(|_| mark));
    }

    /// For each `dress` of a mark, its typeface when it isn't bold, and when it is.
    pub fn typefaces(
        &self,
        mut find: impl FnMut(&[&str], bool) -> Option<FontFamily>,
    ) -> Vec<[Option<FontFamily>; 2]> {
        let kept = self.kept.iter().map(|(css, _)| {
            let names = typefaces_of(css);
            [find(&names, false), find(&names, true)]
        });
        kept.collect()
    }

    pub fn is_code(&self) -> bool {
        self.is_code
    }

    pub fn marks(&self) -> Rc<RefCell<Vec<Mark>>> {
        Rc::clone(&self.marks)
    }

    fn read(&self) -> Ref<'_, Vec<Mark>> {
        self.marks.borrow()
    }

    pub fn rich(&self) -> Rich {
        let mut blocks: Vec<Block> = Vec::new();
        let all = self.read();
        let mut marks = &all[..];
        for line in self.text.split('\n') {
            let (own, after) = marks.split_at(line.chars().count());
            let first = own.first().or(after.first()).copied().unwrap_or_default();
            let look = first.look;
            marks = after.get(1..).unwrap_or_default();
            let mut cells = vec![Vec::new()];
            for (letter, mark) in line.chars().zip(own) {
                if look == Look::Row && letter == '\t' {
                    cells.push(Vec::new());
                } else if let Some(cell) = cells.last_mut() {
                    self.add(cell, letter, *mark);
                }
            }
            // Lines of code belong together.
            if look == Look::Code
                && let Some(before) = blocks.last_mut().filter(|block| block.look == look)
                && let Some(cell) = before.cells.first_mut()
            {
                self.add(cell, '\n', Mark::default());
                for (letter, mark) in line.chars().zip(own) {
                    self.add(cell, letter, *mark);
                }
                continue;
            }
            let css = self.kept[first.block].0.clone();
            blocks.push(Block { look, css, cells });
        }
        Rich {
            is_code: self.is_code,
            blocks,
        }
    }

    /// What all of these letters have. For none, it is what the next one gets there.
    pub fn style(&self, letters: Range<usize>) -> Style {
        if letters.is_empty() {
            return self.at(letters.start).style;
        }
        let all = self.read();
        let marks = all.get(letters).unwrap_or_default();
        std::array::from_fn(|which| marks.iter().all(|mark| mark.style[which]))
    }

    /// Changes one of the four things.
    pub fn switch(&mut self, letters: Range<usize>, which: usize) {
        let mut style = self.style(letters.clone());
        style[which] = !style[which];
        if letters.is_empty() {
            self.next = Some((letters.start, style));
        }
        let mut marks = self.marks.borrow_mut();
        for mark in marks.get_mut(letters).unwrap_or_default() {
            mark.style[which] = style[which];
        }
    }

    /// What a new letter there looks like.
    fn at(&self, place: usize) -> Mark {
        let marks = self.read();
        let after = marks.get(place).copied();
        let before = place.checked_sub(1).and_then(|before| {
            let letter = self.text.chars().nth(before)?;
            Some((letter, marks[before]))
        });
        let mut mark = match (before, after) {
            (Some((letter, mark)), _) if letter != '\n' => mark,
            // It is the first in its line.
            (_, Some(mark)) => mark,
            // After a heading comes text.
            (Some((_, mark)), None) if matches!(mark.look, Look::Title | Look::Heading) => {
                Mark::default()
            }
            (Some((_, mark)), None) => mark,
            (None, None) => Mark::default(),
        };
        if let Some((_, style)) = self.next.filter(|(next, _)| *next == place) {
            mark.style = style;
        }
        mark
    }

    fn add(&self, cell: &mut Vec<Run>, letter: char, mark: Mark) {
        let [bold, italic, underline, strike] = mark.style;
        let (css, link) = self.kept[mark.dress].clone();
        let run = Run {
            text: letter.into(),
            bold,
            italic,
            underline,
            strike,
            css,
            link,
        };
        match cell.last_mut().filter(|last| last.looks_like(&run)) {
            Some(last) => last.text.push(letter),
            None => cell.push(run),
        }
    }

    fn byte(&self, letter: usize) -> usize {
        let mut letters = self.text.char_indices();
        letters
            .nth(letter)
            .map_or(self.text.len(), |(byte, _)| byte)
    }
}

impl TextBuffer for Styled {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.text
    }

    fn insert_text(&mut self, text: &str, place: CharIndex) -> usize {
        let place = place.0.min(self.read().len());
        let mark = self.at(place);
        self.text.insert_str(self.byte(place), text);
        let count = text.chars().count();
        let new = std::iter::repeat_n(mark, count);
        self.marks.borrow_mut().splice(place..place, new);
        self.next = None;
        count
    }

    fn delete_char_range(&mut self, letters: Range<CharIndex>) {
        let (start, end) = (letters.start.0, letters.end.0.min(self.read().len()));
        if start < end {
            self.text.drain(self.byte(start)..self.byte(end));
            self.marks.borrow_mut().drain(start..end);
        }
        self.next = None;
    }

    /// Undoing something does this. What stays the same keeps its look.
    fn replace_with(&mut self, text: &str) {
        let (old, new): (Vec<_>, Vec<_>) = (self.text.chars().collect(), text.chars().collect());
        let same = old.iter().zip(&new).take_while(|(old, new)| old == new);
        let start = same.count();
        let after = old[start..].iter().rev().zip(new[start..].iter().rev());
        let end = after.take_while(|(old, new)| old == new).count();
        self.delete_char_range(CharIndex(start)..CharIndex(old.len() - end));
        let middle: String = new[start..new.len() - end].iter().collect();
        self.insert_text(&middle, CharIndex(start));
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(html: &str) -> Styled {
        Styled::new(&Rich::read(html, usize::MAX))
    }

    #[test]
    fn it_comes_back_as_it_was() {
        let html = "<h1>Notes</h1><p>One <b>two</b></p><ul><li>a<li>b</ul>\
                    <table><tr><td>x<td><i>1</i></table><pre>if a:\n  b</pre>";
        let rich = Rich::read(html, usize::MAX);
        assert_eq!(rich.blocks.len(), 6);
        assert_eq!(Styled::new(&rich).rich(), rich);
        let html = "<h1 style='text-align:center'>Red</h1><p style='color:red;margin-left:1cm'>\
                    One <a href='https://example.org'>two</a></p>";
        let rich = Rich::read_all(html);
        assert_eq!(rich.blocks[1].cells[0][1].css, "color:red");
        assert_eq!(Styled::new(&rich).rich(), rich);
    }

    #[test]
    fn new_letters_look_like_those_beside_them() {
        let mut text = read("<h1>Title</h1><p>a<b>b</b></p>");
        assert_eq!(text.as_str(), "Title\nab");
        text.insert_text("c", CharIndex(8));
        assert_eq!(text.style(8..9), [true, false, false, false]);
        // At the start of a line, those after it count.
        text.insert_text("d", CharIndex(6));
        assert_eq!(text.read()[6].look, Look::Text);
        // Someone goes on below a heading.
        let mut text = read("<h1>Title</h1>");
        text.insert_text("\n", CharIndex(5));
        text.insert_text("x", CharIndex(6));
        let looks = text.rich().blocks.into_iter().map(|block| block.look);
        assert_eq!(looks.collect::<Vec<_>>(), [Look::Title, Look::Text]);
    }

    #[test]
    fn a_style_is_for_what_is_selected_or_comes_next() {
        let mut text = read("<p>one two</p>");
        text.switch(0..3, 0);
        assert!(text.style(0..3)[0] && !text.style(0..5)[0]);
        text.switch(0..5, 0);
        assert!(text.style(0..5)[0]);
        text.switch(0..5, 0);
        assert!(!text.style(0..1)[0]);
        text.switch(7..7, 1);
        assert!(text.style(7..7)[1]);
        text.insert_text("é!", CharIndex(7));
        assert!(text.style(7..9)[1] && !text.style(6..7)[1]);
        text.replace_with("one tw!");
        assert_eq!(text.as_str(), "one tw!");
        assert!(text.style(6..7)[1]);
    }
}
