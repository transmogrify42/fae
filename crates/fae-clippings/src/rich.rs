//! Formatted text, as far as cards show it: what is bold and so on, headings, lists and tables. Apps
//! write HTML in many ways. All of them become the same few things here, so nothing in it can run, or
//! ask for something from the network.

use scraper::{ElementRef, Html, Node};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rich {
    pub font: Font,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Font {
    /// What HTML has if it says nothing.
    #[default]
    Serif,
    Sans,
    Mono,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    #[default]
    Text,
    /// The largest one.
    Title,
    Heading,
    Item,
    /// Of a table.
    Row,
    /// Its spaces and lines count.
    Code,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Block {
    pub look: Look,
    /// Only rows have more than one.
    pub cells: Vec<Vec<Run>>,
}

/// Text that looks the same from its start to its end.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub underline: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub strike: bool,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde needs it")]
fn is_false(is: &bool) -> bool {
    !is
}

/// Deeper than this, nobody has written it.
const DEEPEST: usize = 200;

impl Rich {
    /// Reads HTML, up to about this many letters of its text.
    pub fn read(html: &str, most: usize) -> Self {
        // Windows puts something before it.
        let html = html.find('<').map_or(html, |start| &html[start..]);
        let page = Html::parse_document(html);
        let mut reader = Reader {
            blocks: Vec::new(),
            left: most,
        };
        reader.children(page.root_element(), &Run::default(), Look::Text, 0);
        let mut blocks = reader.blocks;
        for block in &mut blocks {
            block
                .cells
                .iter_mut()
                .for_each(|cell| tidy(cell, block.look));
        }
        blocks.retain(|block| block.cells.iter().any(|cell| !cell.is_empty()));
        Self {
            font: font(html),
            blocks,
        }
    }

    /// Whether there is anything that plain text doesn't have.
    pub fn is_plain(&self) -> bool {
        self.blocks.iter().all(|block| {
            let is_plain = |run: &Run| !(run.bold || run.italic || run.underline || run.strike);
            block.look == Look::Text && block.cells.iter().flatten().all(is_plain)
        })
    }

    pub fn text(&self) -> String {
        let cell = |cell: &Vec<Run>| cell.iter().map(|run| run.text.as_str()).collect::<String>();
        let block = |block: &Block| block.cells.iter().map(cell).collect::<Vec<_>>().join("\t");
        self.blocks.iter().map(block).collect::<Vec<_>>().join("\n")
    }

    /// For apps. The page makes the same.
    pub fn html(&self) -> String {
        let mut html = String::from(match self.font {
            Font::Serif => r#"<meta charset="utf-8"><div style="font-family: serif">"#,
            Font::Sans => r#"<meta charset="utf-8"><div style="font-family: sans-serif">"#,
            Font::Mono => r#"<meta charset="utf-8"><div style="font-family: monospace">"#,
        });
        let mut before = Look::Text;
        for block in &self.blocks {
            if block.look != before {
                html += around(before).1;
                html += around(block.look).0;
                before = block.look;
            }
            let tag = match block.look {
                Look::Text => "p",
                Look::Title => "h1",
                Look::Heading => "h2",
                Look::Item => "li",
                Look::Row => "tr",
                Look::Code => "pre",
            };
            html += &format!("<{tag}>");
            for cell in &block.cells {
                let cell: String = cell.iter().map(Run::html).collect();
                html += &match block.look {
                    Look::Row => format!("<td>{cell}</td>"),
                    _ => cell,
                };
            }
            html += &format!("</{tag}>");
        }
        html + around(before).1 + "</div>"
    }
}

/// What goes around several blocks that look the same.
fn around(look: Look) -> (&'static str, &'static str) {
    match look {
        Look::Item => ("<ul>", "</ul>"),
        Look::Row => ("<table>", "</table>"),
        _ => ("", ""),
    }
}

impl Run {
    fn html(&self) -> String {
        let mut html = self.text.replace('&', "&amp;").replace('<', "&lt;");
        html = html.replace('>', "&gt;").replace('\n', "<br>");
        for (is, tag) in [
            (self.bold, "b"),
            (self.italic, "i"),
            (self.underline, "u"),
            (self.strike, "s"),
        ] {
            if is {
                html = format!("<{tag}>{html}</{tag}>");
            }
        }
        html
    }

    fn looks_like(&self, other: &Self) -> bool {
        (self.bold, self.italic, self.underline, self.strike)
            == (other.bold, other.italic, other.underline, other.strike)
    }
}

struct Reader {
    blocks: Vec<Block>,
    /// How many letters still fit.
    left: usize,
}

impl Reader {
    fn children(&mut self, of: ElementRef, style: &Run, look: Look, depth: usize) {
        for child in of.children() {
            if self.left == 0 {
                return;
            }
            if let Node::Text(text) = child.value() {
                self.write(text, style, look);
            } else if let Some(child) = ElementRef::wrap(child) {
                self.element(child, style, look, depth + 1);
            }
        }
    }

    fn element(&mut self, element: ElementRef, style: &Run, look: Look, depth: usize) {
        let name = element.value().name();
        if depth > DEEPEST || matches!(name, "head" | "style" | "script" | "title" | "template") {
            return;
        }
        let style = styled(element, style);
        let own = match name {
            "h1" => Some(Look::Title),
            "h2" | "h3" | "h4" | "h5" | "h6" => Some(Look::Heading),
            "li" => Some(Look::Item),
            "tr" => Some(Look::Row),
            "pre" => Some(Look::Code),
            _ => None,
        };
        match name {
            "br" => self.write_line(look),
            // What is in a cell stays in one line.
            "td" | "th" if look == Look::Row => {
                if let Some(row) = self.blocks.last_mut() {
                    row.cells.push(Vec::new());
                }
                self.children(element, &style, look, depth);
            }
            _ if look == Look::Row => self.children(element, &style, look, depth),
            "p" | "div" | "ul" | "ol" | "table" | "blockquote" | "section" | "article" | "body" => {
                // A list in a table of contents, a paragraph in a list, and so on.
                self.start(look);
                self.children(element, &style, look, depth);
                self.start(look);
            }
            _ => match own {
                Some(own) => {
                    self.start(own);
                    self.children(element, &style, own, depth);
                    self.start(look);
                }
                None => self.children(element, &style, look, depth),
            },
        }
    }

    /// A new block, unless the last one has nothing in it yet.
    fn start(&mut self, look: Look) {
        let cells = if look == Look::Row {
            Vec::new()
        } else {
            vec![Vec::new()]
        };
        let block = Block { look, cells };
        let is_unused = |last: &Block| {
            let mut runs = last.cells.iter().flatten();
            runs.all(|run| run.text.trim().is_empty())
        };
        match self.blocks.last_mut().filter(|last| is_unused(last)) {
            // The first paragraph in a list belongs to its item.
            Some(last) if last.look == Look::Item && look == Look::Item => {}
            Some(last) => *last = block,
            None => self.blocks.push(block),
        }
    }

    fn write_line(&mut self, look: Look) {
        if look == Look::Row {
            self.write(" ", &Run::default(), look);
        } else {
            let line = Run {
                text: "\n".into(),
                ..Run::default()
            };
            self.cell(look).push(line);
        }
    }

    fn write(&mut self, text: &str, style: &Run, look: Look) {
        let mut text: String = if look == Look::Code {
            text.into()
        } else {
            text.chars()
                .map(|c| if is_space(c) { ' ' } else { c })
                .collect()
        };
        if text.trim().is_empty() && look == Look::Row && self.cells_of_last() == 0 {
            // Between two cells.
            return;
        }
        let end = text.char_indices().nth(self.left).map(|(end, _)| end);
        self.left -= text.chars().count().min(self.left);
        text.truncate(end.unwrap_or(text.len()));
        let run = Run {
            text,
            ..style.clone()
        };
        self.cell(look).push(run);
    }

    fn cells_of_last(&self) -> usize {
        self.blocks.last().map_or(0, |last| last.cells.len())
    }

    /// Where text goes now.
    fn cell(&mut self, look: Look) -> &mut Vec<Run> {
        if self.blocks.is_empty() {
            self.blocks.push(Block {
                look,
                cells: Vec::new(),
            });
        }
        let last = self.blocks.last_mut().expect("there is one now");
        if last.cells.is_empty() {
            last.cells.push(Vec::new());
        }
        last.cells.last_mut().expect("there is one now")
    }
}

/// What HTML treats as a space. A fixed space stays.
fn is_space(letter: char) -> bool {
    matches!(letter, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

/// Joins what looks the same, and leaves out the spaces that nobody would see.
fn tidy(cell: &mut Vec<Run>, look: Look) {
    let mut all: Vec<Run> = Vec::new();
    for mut run in cell.drain(..) {
        if look != Look::Code {
            let mut follows_space = all
                .last()
                .is_none_or(|last| last.text.ends_with([' ', '\n']));
            run.text.retain(|letter| {
                let is_double = letter == ' ' && follows_space;
                follows_space = letter == ' ' || letter == '\n';
                !is_double
            });
        }
        if run.text.is_empty() {
            continue;
        }
        match all.last_mut().filter(|last| last.looks_like(&run)) {
            Some(last) => last.text += &run.text,
            None => all.push(run),
        }
    }
    while let Some(last) = all.last_mut() {
        last.text
            .truncate(last.text.trim_end_matches([' ', '\n']).len());
        if !last.text.is_empty() {
            break;
        }
        all.pop();
    }
    *cell = all;
}

fn styled(element: ElementRef, before: &Run) -> Run {
    let mut style = before.clone();
    match element.value().name() {
        "b" | "strong" | "th" => style.bold = true,
        "i" | "em" => style.italic = true,
        "u" | "ins" => style.underline = true,
        "s" | "strike" | "del" => style.strike = true,
        _ => {}
    }
    let own = element
        .value()
        .attr("style")
        .unwrap_or_default()
        .to_lowercase();
    for rule in own.split(';') {
        let Some((name, value)) = rule.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "font-weight" => {
                style.bold = value.starts_with("bold")
                    || value.parse().is_ok_and(|weight: u32| weight >= 600);
            }
            "font-style" => style.italic = value.starts_with("italic"),
            "text-decoration" | "text-decoration-line" => {
                style.underline |= value.contains("underline");
                style.strike |= value.contains("line-through");
            }
            _ => {}
        }
    }
    style
}

/// The kind of the first typeface that it names.
fn font(html: &str) -> Font {
    let html = html.to_lowercase();
    let named = ["font-family:", "face=\""].iter().filter_map(|name| {
        let start = html.find(name)?;
        Some((start, &html[start + name.len()..]))
    });
    let Some((_, first)) = named.min_by_key(|(start, _)| *start) else {
        return Font::Serif;
    };
    let first = first.split([';', '}', '>']).next().unwrap_or_default();
    let has = |names: &[&str]| names.iter().any(|name| first.contains(name));
    if has(&["mono", "courier", "consol", "menlo"]) {
        Font::Mono
    } else if !has(&["sans"]) && has(&["serif", "times", "georgia", "garamond", "cambria"]) {
        Font::Serif
    } else {
        Font::Sans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(rich: &Rich) -> Vec<(Look, String)> {
        let block = |block: &Block| {
            let one = Rich {
                blocks: vec![block.clone()],
                ..Rich::default()
            };
            (block.look, one.text())
        };
        rich.blocks.iter().map(block).collect()
    }

    #[test]
    fn only_the_text_and_its_look_stay() {
        let html = r#"<html><head><style>p { color: red }</style><title>no</title></head><body>
            <h1>Lift with
              the flap</h1><script>alert(1)</script>
            <p>It <b>stalls</b> <span style="font-weight: 700; font-style:italic">early</span>.<br>
            More <img src="https://example.org/x.png"> here</p>
            <ul><li><p>one</p></li><li>two</li></ul>
            <table><tr><td>Angle</td> <td><p>Lift</p></td></tr></table></body></html>"#;
        let rich = Rich::read(html, 10_000);
        let expected = [
            (Look::Title, "Lift with the flap"),
            (Look::Text, "It stalls early.\nMore here"),
            (Look::Item, "one"),
            (Look::Item, "two"),
            (Look::Row, "Angle\tLift"),
        ];
        assert_eq!(
            looks(&rich),
            expected.map(|(look, text)| (look, text.to_owned()))
        );
        let runs = &rich.blocks[1].cells[0];
        assert!(runs[1].bold && !runs[1].italic && runs[1].text == "stalls");
        assert!(runs[3].bold && runs[3].italic, "{runs:?}");
        // What it writes reads the same.
        assert_eq!(Rich::read(&rich.html(), 10_000), rich);
        assert!(!rich.html().contains("example.org"));
    }

    #[test]
    fn it_stops_when_there_is_enough() {
        let html = format!("<p>{}</p>", "é".repeat(5000));
        assert_eq!(Rich::read(&html, 100).text().chars().count(), 100);
        let deep = "<div>".repeat(5000) + "x";
        Rich::read(&deep, 100);
    }

    #[test]
    fn typefaces_have_a_kind() {
        for (html, kind) in [
            ("<p>a</p>", Font::Serif),
            (
                "<p style='font-family: Inter, sans-serif'>a</p>",
                Font::Sans,
            ),
            (
                r#"<font face="Liberation Serif, serif">a</font>"#,
                Font::Serif,
            ),
            (
                "<pre style='font-family:JetBrains Mono'>a</pre>",
                Font::Mono,
            ),
        ] {
            assert_eq!(Rich::read(html, 10).font, kind, "{html}");
        }
    }
}
