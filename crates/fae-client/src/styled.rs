//! Text with a look, for a field in which someone changes it.

use egui::TextBuffer;
use egui::text::CharIndex;
use fae_clippings::{Block, Font, Look, Rich, Run};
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
}

pub struct Styled {
    text: String,
    /// One for each letter. The field only shows the text to whoever lays it out, who has these too.
    marks: Rc<RefCell<Vec<Mark>>>,
    font: Font,
    /// What someone has just chosen for the next letter, and where that would be.
    next: Option<(usize, Style)>,
}

impl Styled {
    pub fn new(rich: &Rich) -> Self {
        let mut new = Self {
            text: String::new(),
            marks: Rc::default(),
            font: rich.font,
            next: None,
        };
        for (index, block) in rich.blocks.iter().enumerate() {
            let look = block.look;
            if index > 0 {
                let look = rich.blocks[index - 1].look;
                let style = Style::default();
                new.push("\n", Mark { style, look });
            }
            for (index, cell) in block.cells.iter().enumerate() {
                if index > 0 {
                    let style = Style::default();
                    new.push("\t", Mark { style, look });
                }
                for run in cell {
                    let style = [run.bold, run.italic, run.underline, run.strike];
                    new.push(&run.text, Mark { style, look });
                }
            }
        }
        new
    }

    fn push(&mut self, text: &str, mark: Mark) {
        self.text += text;
        self.marks.borrow_mut().extend(text.chars().map(|_| mark));
    }

    pub fn font(&self) -> Font {
        self.font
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
            let look = own
                .first()
                .or(after.first())
                .map_or(Look::Text, |mark| mark.look);
            marks = after.get(1..).unwrap_or_default();
            let mut cells = vec![Vec::new()];
            for (letter, mark) in line.chars().zip(own) {
                if look == Look::Row && letter == '\t' {
                    cells.push(Vec::new());
                } else if let Some(cell) = cells.last_mut() {
                    add(cell, letter, mark.style);
                }
            }
            // Lines of code belong together.
            if look == Look::Code
                && let Some(before) = blocks.last_mut().filter(|block| block.look == look)
                && let Some(cell) = before.cells.first_mut()
            {
                add(cell, '\n', Style::default());
                for (letter, mark) in line.chars().zip(own) {
                    add(cell, letter, mark.style);
                }
                continue;
            }
            blocks.push(Block { look, cells });
        }
        Rich {
            font: self.font,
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
            (Some((_, mark)), None) => Mark {
                // After a heading comes text.
                look: match mark.look {
                    Look::Title | Look::Heading => Look::Text,
                    look => look,
                },
                ..mark
            },
            (None, None) => Mark::default(),
        };
        if let Some((_, style)) = self.next.filter(|(next, _)| *next == place) {
            mark.style = style;
        }
        mark
    }

    fn byte(&self, letter: usize) -> usize {
        let mut letters = self.text.char_indices();
        letters
            .nth(letter)
            .map_or(self.text.len(), |(byte, _)| byte)
    }
}

fn add(cell: &mut Vec<Run>, letter: char, style: Style) {
    let [bold, italic, underline, strike] = style;
    let same = |run: &&mut Run| [run.bold, run.italic, run.underline, run.strike] == style;
    if let Some(run) = cell.last_mut().filter(same) {
        run.text.push(letter);
        return;
    }
    cell.push(Run {
        text: letter.into(),
        bold,
        italic,
        underline,
        strike,
    });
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
