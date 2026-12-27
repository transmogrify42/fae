//! Formatted text, as far as cards show it: what is bold and so on, headings, lists and tables. Apps
//! write HTML in many ways. All of them become the same few things here, so nothing in it can run, or
//! ask for something from the network.
//!
//! Whoever changes some of it also needs its typefaces, sizes and colors, so that an app gets those
//! back. Only the CSS below comes along, and only with values that are harmless. Cards only need the
//! names of the typefaces, and show those that are installed.

use html5ever::tendril::TendrilSink;
use html5ever::{Attribute, ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rich {
    /// It has the letters of a terminal or an editor, which all are as wide.
    pub is_code: bool,
    pub blocks: Vec<Block>,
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
    #[serde(skip_serializing_if = "String::is_empty")]
    pub css: String,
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
    #[serde(skip_serializing_if = "String::is_empty")]
    pub css: String,
    /// Where it leads to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
}

/// What stays of the CSS of text and of whole blocks.
const TEXT_CSS: [&str; 4] = ["color", "background-color", "font-family", "font-size"];
const BLOCK_CSS: [&str; 6] = [
    "text-align",
    "line-height",
    "margin-top",
    "margin-bottom",
    "margin-left",
    "text-indent",
];
const LONGEST_VALUE: usize = 200;
const LONGEST_NAME: usize = 64;
const MOST_NAMES: usize = 4;
/// These name no typeface.
const GENERIC: [&str; 11] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "emoji",
    "math",
    "inherit",
    "initial",
    "unset",
];
const LONGEST_LINK: usize = 2000;
/// More rules than this, no clipboard needs.
const MOST_RULES: usize = 500;

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde needs it")]
fn is_false(is: &bool) -> bool {
    !is
}

/// Deeper than this, nobody has written it.
const DEEPEST: usize = 200;

impl Rich {
    /// What a card shows of HTML, up to about this many letters of its text.
    pub fn read(html: &str, most: usize) -> Self {
        Self::read_with(html, most, false)
    }

    /// All of it, for someone who changes it.
    pub fn read_all(html: &str) -> Self {
        Self::read_with(html, usize::MAX, true)
    }

    fn read_with(html: &str, most: usize, keeps_css: bool) -> Self {
        // Windows puts something before it.
        let html = html.find('<').map_or(html, |start| &html[start..]);
        let page = parse_document(RcDom::default(), ParseOpts::default()).one(html);
        let mut reader = Reader {
            blocks: Vec::new(),
            left: most,
            rules: rules_of(&page.document),
            keeps_css,
        };
        reader.children(&page.document, &Style::default(), Look::Text, 0);
        let mut blocks = reader.blocks;
        for block in &mut blocks {
            block
                .cells
                .iter_mut()
                .for_each(|cell| tidy(cell, block.look));
        }
        blocks.retain(|block| block.cells.iter().any(|cell| !cell.is_empty()));
        Self {
            is_code: is_code(html),
            blocks,
        }
    }

    /// Whether there is anything that plain text doesn't have.
    pub fn is_plain(&self) -> bool {
        self.blocks.iter().all(|block| {
            let bare = Run::default();
            let is_plain = |run: &Run| run.looks_like(&bare);
            block.look == Look::Text
                && block.css.is_empty()
                && block.cells.iter().flatten().all(is_plain)
        })
    }

    pub fn text(&self) -> String {
        let cell = |cell: &Vec<Run>| cell.iter().map(|run| run.text.as_str()).collect::<String>();
        let block = |block: &Block| block.cells.iter().map(cell).collect::<Vec<_>>().join("\t");
        self.blocks.iter().map(block).collect::<Vec<_>>().join("\n")
    }

    /// For apps. The page makes the same.
    pub fn html(&self) -> String {
        let mut html = String::from(r#"<meta charset="utf-8">"#);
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
            html += &format!("<{tag}{}>", style(&block.css));
            for cell in &block.cells {
                let cell: String = cell.iter().map(Run::html).collect();
                html += &match block.look {
                    Look::Row => format!("<td>{cell}</td>"),
                    _ => cell,
                };
            }
            html += &format!("</{tag}>");
        }
        html + around(before).1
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
        if !self.link.is_empty() {
            html = format!("<a href=\"{}\">{html}</a>", quoted(&self.link));
        }
        if !self.css.is_empty() {
            html = format!("<span{}>{html}</span>", style(&self.css));
        }
        html
    }

    pub fn looks_like(&self, other: &Self) -> bool {
        (self.bold, self.italic, self.underline, self.strike)
            == (other.bold, other.italic, other.underline, other.strike)
            && self.css == other.css
            && self.link == other.link
    }
}

fn style(css: &str) -> String {
    if css.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", quoted(css))
    }
}

fn quoted(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;")
}

/// What comes from the elements around it.
#[derive(Clone, Default)]
struct Style {
    run: Run,
    block: String,
}

/// The start of an element.
struct Tag<'a> {
    name: &'a str,
    attributes: &'a [Attribute],
}

impl Tag<'_> {
    fn own(&self, name: &str) -> &str {
        let mut all = self.attributes.iter();
        let own = all.find(|own| &*own.name.local == name);
        own.map_or("", |own| &own.value)
    }
}

/// CSS for all elements with this name, if it has one, and these classes.
struct Rule {
    element: String,
    classes: Vec<String>,
    css: String,
}

impl Rule {
    fn is_for(&self, tag: &Tag) -> bool {
        let has = |class: &String| tag.own("class").split_whitespace().any(|own| own == class);
        (self.element.is_empty() || self.element == tag.name) && self.classes.iter().all(has)
    }
}

struct Reader {
    blocks: Vec<Block>,
    /// How many letters still fit.
    left: usize,
    /// Of its style sheets, those for single elements and classes.
    rules: Vec<Rule>,
    keeps_css: bool,
}

impl Reader {
    fn children(&mut self, of: &Handle, style: &Style, look: Look, depth: usize) {
        for child in of.children.borrow().iter() {
            if self.left == 0 {
                return;
            }
            match &child.data {
                NodeData::Text { contents } => self.write(&contents.borrow(), &style.run, look),
                NodeData::Element { name, attrs, .. } => {
                    let tag = Tag {
                        name: &name.local,
                        attributes: &attrs.borrow(),
                    };
                    self.element(child, &tag, style, look, depth + 1);
                }
                _ => {}
            }
        }
    }

    fn element(&mut self, element: &Handle, tag: &Tag, style: &Style, look: Look, depth: usize) {
        let name = tag.name;
        if depth > DEEPEST || matches!(name, "head" | "style" | "script" | "title" | "template") {
            return;
        }
        let before = &style.block;
        let style = self.styled(tag, style);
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
                self.start(look, &style.block);
                self.children(element, &style, look, depth);
                self.start(look, before);
            }
            _ => match own {
                Some(own) => {
                    self.start(own, &style.block);
                    self.children(element, &style, own, depth);
                    self.start(look, before);
                }
                None => self.children(element, &style, look, depth),
            },
        }
    }

    /// A new block, unless the last one has nothing in it yet.
    fn start(&mut self, look: Look, css: &str) {
        let cells = if look == Look::Row {
            Vec::new()
        } else {
            vec![Vec::new()]
        };
        let css = css.to_owned();
        let block = Block { look, css, cells };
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
                ..Block::default()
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

/// The rules of its style sheets for elements and classes, such as `h1.western`. Those for classes
/// come last, because they count more.
fn rules_of(page: &Handle) -> Vec<Rule> {
    let mut text = String::new();
    let mut left = vec![(page.clone(), false)];
    while let Some((node, is_sheet)) = left.pop() {
        let is_sheet = match &node.data {
            NodeData::Text { contents } if is_sheet => {
                text += &contents.borrow();
                continue;
            }
            NodeData::Element { name, .. } => &*name.local == "style",
            _ => false,
        };
        let children = node.children.borrow();
        left.extend(children.iter().rev().map(|child| (child.clone(), is_sheet)));
    }
    let text = text.replace("<!--", "").replace("-->", "");
    let mut rest = text.as_str();
    let mut bare = String::new();
    while let Some((before, after)) = rest.split_once("/*") {
        bare += before;
        rest = after.split_once("*/").map_or("", |(_, rest)| rest);
    }
    bare += rest;
    let mut rules = Vec::new();
    for rule in bare.split('}').take(MOST_RULES) {
        let Some((names, own)) = rule.split_once('{') else {
            continue;
        };
        let is_simple = |name: &&str| {
            name.chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "._-".contains(letter))
        };
        for name in names.split(',').map(str::trim).filter(is_simple) {
            let mut parts = name.split('.').map(str::to_owned);
            rules.push(Rule {
                element: parts.next().unwrap_or_default().to_lowercase(),
                classes: parts.collect(),
                css: own.to_owned(),
            });
        }
    }
    rules.retain(|rule| !rule.element.is_empty() || !rule.classes.is_empty());
    rules.sort_by_key(|rule| !rule.classes.is_empty());
    rules
}

impl Reader {
    fn styled(&self, tag: &Tag, before: &Style) -> Style {
        let mut style = before.clone();
        let run = &mut style.run;
        let name = tag.name;
        let own = |name| tag.own(name);
        match name {
            "b" | "strong" | "th" => run.bold = true,
            "i" | "em" => run.italic = true,
            "u" | "ins" => run.underline = true,
            "s" | "strike" | "del" => run.strike = true,
            "a" if self.keeps_css && is_link(own("href")) => run.link = own("href").into(),
            "font" if !self.keeps_css => {
                // Many only have a color.
                if !own("face").is_empty() {
                    name_typefaces(&mut run.css, own("face"));
                }
            }
            "font" => {
                put(&mut run.css, "color", own("color"));
                put(&mut run.css, "font-family", own("face"));
                let size = match own("size") {
                    "1" => "x-small",
                    "2" => "small",
                    "3" => "medium",
                    "4" => "large",
                    "5" => "x-large",
                    "6" => "xx-large",
                    "7" => "xxx-large",
                    _ => "",
                };
                put(&mut run.css, "font-size", size);
            }
            _ => {}
        }
        let sheets = self.rules.iter();
        let sheets = sheets.filter(|rule| rule.is_for(tag));
        let sheets = sheets.map(|rule| rule.css.as_str());
        for rule in sheets.chain([own("style")]).flat_map(|own| own.split(';')) {
            if let Some((property, value)) = rule.split_once(':') {
                let property = property.trim().to_lowercase();
                self.apply(&mut style, name, &property, value.trim());
            }
        }
        style
    }

    fn apply(&self, style: &mut Style, element: &str, property: &str, value: &str) {
        let run = &mut style.run;
        let small = value.to_lowercase();
        match property {
            // A heading is bold anyway.
            "font-weight" if !matches!(element, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                run.bold = small.starts_with("bold")
                    || small.parse().is_ok_and(|weight: u32| weight >= 600);
            }
            "font-style" => run.italic = small.starts_with("italic"),
            "text-decoration" | "text-decoration-line" => {
                run.underline |= small.contains("underline");
                run.strike |= small.contains("line-through");
            }
            "font-family" if !self.keeps_css => name_typefaces(&mut run.css, value),
            _ if !self.keeps_css => {}
            "background" => put(&mut run.css, "background-color", value),
            _ if TEXT_CSS.contains(&property) => put(&mut run.css, property, value),
            _ if BLOCK_CSS.contains(&property) => put(&mut style.block, property, value),
            _ => {}
        }
    }
}

/// The typefaces that something was copied in, the best one first.
pub fn typefaces_of(css: &str) -> Vec<&str> {
    let own = css
        .split(';')
        .find_map(|rule| rule.strip_prefix("font-family:"));
    own.map(typefaces).unwrap_or_default()
}

/// Only plain names, because they go into CSS, and nothing generic.
fn typefaces(value: &str) -> Vec<&str> {
    let is_name = |name: &&str| {
        let mut letters = name.chars();
        letters.all(|letter| letter.is_alphanumeric() || " .&+-_".contains(letter))
            && name.chars().any(char::is_alphanumeric)
            && name.chars().count() <= LONGEST_NAME
            && !name.starts_with("ui-")
            && !GENERIC.contains(&&*name.to_lowercase())
    };
    let names = value.split(',');
    let names = names.map(|name| name.trim().trim_matches(['"', '\'']).trim());
    names.filter(is_name).take(MOST_NAMES).collect()
}

/// Nothing if there are only generic ones, so that a card looks as usual.
fn name_typefaces(css: &mut String, value: &str) {
    let names = typefaces(value);
    if names.is_empty() {
        css.clear();
    } else {
        put(css, "font-family", &names.join(", "));
    }
}

fn is_link(address: &str) -> bool {
    let starts = ["https://", "http://", "mailto:"];
    address.len() <= LONGEST_LINK && starts.iter().any(|start| address.starts_with(start))
}

/// Sets this in the CSS, if it is harmless. Nothing here can load something or end the attribute.
fn put(css: &mut String, name: &str, value: &str) {
    let value = value.replace('"', "'");
    let functions = ["rgb(", "rgba(", "hsl(", "hsla("];
    let is_color = functions.iter().any(|start| value.starts_with(start));
    let is_harmless = |letter: char| {
        letter.is_alphanumeric()
            || " #%.,'+-_".contains(letter)
            || is_color && "()/".contains(letter)
    };
    let says_nothing = ["", "inherit", "initial", "unset", "transparent"].contains(&&*value);
    if says_nothing || value.chars().count() > LONGEST_VALUE || !value.chars().all(is_harmless) {
        return;
    }
    let is_other = |rule: &&str| rule.split_once(':').is_some_and(|(other, _)| other != name);
    let mut all: Vec<_> = css.split(';').filter(is_other).collect();
    let new = format!("{name}:{value}");
    all.push(&new);
    *css = all.join(";");
}

/// Whether the first typeface that it names is one for code.
fn is_code(html: &str) -> bool {
    let html = html.to_lowercase();
    let named = ["font-family:", "face=\""].iter().filter_map(|name| {
        let start = html.find(name)?;
        Some((start, &html[start + name.len()..]))
    });
    named
        .min_by_key(|(start, _)| *start)
        .is_some_and(|(_, first)| {
            let first = first.split([';', '}', '>']).next().unwrap_or_default();
            ["mono", "courier", "consol", "menlo"]
                .iter()
                .any(|name| first.contains(name))
        })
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
    fn what_someone_changes_keeps_its_typefaces_and_colors() {
        let html = r##"<style>/* } */ p.western { font-family: "Liberation Serif", serif;
            font-size: 12pt; background: transparent } p { margin-bottom: 0.1in; font-size: 9pt }
            h1 { font-weight: normal }</style>
            <h1><font size="5" color="#c9211e" face="Carlito, sans-serif">Lift</font></h1>
            <p class="western">It <span style='color: rgb(1, 2, 3)'>stalls</span>
            <a href="https://example.org/?a&amp;b">here</a>
            <a href="javascript:x">no</a><i style="color: url(https://example.org);
            font-family: a} b; background: red url(x); position: fixed">x</i></p>"##;
        let rich = Rich::read_all(html);
        let [title, text] = &rich.blocks[..] else {
            panic!("{rich:?}");
        };
        let of_title = "color:#c9211e;font-family:Carlito, sans-serif;font-size:x-large";
        assert_eq!(title.cells[0][0].css, of_title);
        assert_eq!(text.css, "margin-bottom:0.1in");
        let runs = &text.cells[0];
        let font = "font-family:'Liberation Serif', serif;font-size:12pt";
        assert_eq!(runs[0].css, font);
        assert_eq!(runs[1].css, format!("{font};color:rgb(1, 2, 3)"));
        assert_eq!(runs[3].link, "https://example.org/?a&b");
        let last = runs.last().unwrap();
        assert_eq!((&*last.css, &*last.link, last.italic), (font, "", true));
        assert_eq!(Rich::read_all(&rich.html()), rich, "{}", rich.html());
        assert!(!rich.html().contains("url") && !rich.html().contains("javascript"));
        // Cards only need the typefaces.
        let card = Rich::read(html, 1000);
        assert_eq!(card.blocks[0].cells[0][0].css, "font-family:Carlito");
        assert_eq!(
            typefaces_of(&card.blocks[1].cells[0][0].css),
            ["Liberation Serif"]
        );
    }

    #[test]
    fn it_stops_when_there_is_enough() {
        let html = format!("<p>{}</p>", "é".repeat(5000));
        assert_eq!(Rich::read(&html, 100).text().chars().count(), 100);
        let deep = "<div>".repeat(5000) + "x";
        Rich::read(&deep, 100);
    }

    #[test]
    fn only_names_of_typefaces_come_along() {
        for (value, names) in [
            (
                "'Noto Sans', \"M+ 1p\", sans-serif",
                &["Noto Sans", "M+ 1p"][..],
            ),
            ("x'), url(https://example.org/a), Inter", &["Inter"]),
            ("a:b, expression(1), \\41, {}, *, <b>, /**/", &[]),
            ("ui-monospace, Serif, -", &[]),
        ] {
            assert_eq!(typefaces(value), names, "{value}");
        }
        let red = "<p style='font-family: Inter'>a <font color=red>b</font></p>";
        assert_eq!(Rich::read(red, 10).blocks[0].cells[0].len(), 1);
        let bad = r#"<p style="font-family: Inter&quot;}*{background:url(//example.org)}">a</p>"#;
        assert!(Rich::read(bad, 10).is_plain());
    }

    #[test]
    fn code_is_known_by_its_typeface() {
        for (html, is_code) in [
            ("<p>a</p>", false),
            ("<p style='font-family: Fira Mono, monospace'>a</p>", true),
            (r#"<font face="Liberation Serif">a</font>"#, false),
            ("<pre style='font-family:JetBrains Mono'>a</pre>", true),
        ] {
            assert_eq!(Rich::read(html, 10).is_code, is_code, "{html}");
        }
    }
}
