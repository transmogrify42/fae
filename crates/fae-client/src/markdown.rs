//! The little Markdown that messages in the chat can have. The browser has the same.

/// Some text and how it looks.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub kind: Kind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Code,
    Strong,
    Emphasis,
    Struck,
    Link,
    Mention,
    /// Of a recording, in milliseconds. Only answers about one have these.
    Moment(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Vec<Piece>),
    Quote(Vec<Piece>),
    Code(String),
    List {
        is_numbered: bool,
        items: Vec<Vec<Piece>>,
    },
}

/// `names` are those that someone can mention.
pub fn parse(text: &str, names: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.peek() {
        if line.starts_with("```") {
            lines.next();
            let code: Vec<&str> = lines
                .by_ref()
                .take_while(|line| line.trim_end() != "```")
                .collect();
            blocks.push(Block::Code(code.join("\n")));
        } else if line.starts_with("> ") {
            let quoted = std::iter::from_fn(|| lines.next_if(|line| line.starts_with('>')));
            let quoted: Vec<&str> = quoted
                .map(|line| line.strip_prefix("> ").unwrap_or(&line[1..]))
                .collect();
            blocks.push(Block::Quote(inline(&quoted.join("\n"), names)));
        } else if let Some((is_numbered, _)) = item(line) {
            let same = |line: &&str| item(line).is_some_and(|(number, _)| number == is_numbered);
            let items = std::iter::from_fn(|| lines.next_if(same));
            let items = items.filter_map(|line| Some(inline(item(line)?.1, names)));
            blocks.push(Block::List {
                is_numbered,
                items: items.collect(),
            });
        } else {
            let is_plain = |line: &&str| {
                !line.starts_with("```") && !line.starts_with("> ") && item(line).is_none()
            };
            let plain: Vec<&str> = std::iter::from_fn(|| lines.next_if(is_plain)).collect();
            for part in plain.split(|line| line.is_empty()) {
                let part = part.join("\n");
                if !part.trim().is_empty() {
                    blocks.push(Block::Paragraph(inline(part.trim(), names)));
                }
            }
        }
    }
    blocks
}

/// What a line of a list says, and whether the list has numbers.
fn item(line: &str) -> Option<(bool, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let (is_numbered, rest) = match digits {
        0 => (false, line.strip_prefix(['-', '*'])?),
        1..=3 => (true, line[digits..].strip_prefix(['.', ')'])?),
        _ => return None,
    };
    let text = rest.trim_start_matches(' ');
    (text.len() < rest.len()).then_some((is_numbered, text))
}

fn inline(text: &str, names: &[&str]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    // Where the plain text begins, and where to look.
    let (mut from, mut at) = (0, 0);
    while let Some(letter) = text[at..].chars().next() {
        let Some((kind, around, length)) = mark(&text[..at], &text[at..]) else {
            at += letter.len_utf8();
            continue;
        };
        add_plain(&mut pieces, &text[from..at], names);
        let inside = &text[at + around..at + length - around];
        pieces.push(Piece {
            kind,
            text: inside.into(),
        });
        at += length;
        from = at;
    }
    add_plain(&mut pieces, &text[from..], names);
    pieces
}

/// What begins here, how long its marks are, and how long all of it is.
///
/// A mark only counts beside a word, so that 2 * 3 * 4 and some_long_name stay what they are.
fn mark(before: &str, text: &str) -> Option<(Kind, usize, usize)> {
    let first = text.as_bytes()[0];
    if first == b'h' {
        return link(text).map(|length| (Kind::Link, 0, length));
    }
    let around = |mark: &str| {
        let inside = text.strip_prefix(mark)?;
        let end = inside.find([first as char, '\n'])?;
        let is_closed = inside[end..].starts_with(mark);
        let inside = &inside[..end];
        let is_beside = inside == inside.trim() || first == b'`';
        (is_closed && is_beside && !inside.is_empty()).then_some(end + 2 * mark.len())
    };
    let is_in_word = |letter: Option<char>| {
        letter.is_some_and(|letter| is_word(letter) || letter == '_' || letter == first as char)
    };
    let is_alone = |length: &usize| {
        !is_in_word(before.chars().next_back()) && !is_in_word(text[*length..].chars().next())
    };
    match first {
        b'`' => around("`").map(|length| (Kind::Code, 1, length)),
        b'~' => around("~~").map(|length| (Kind::Struck, 2, length)),
        b'*' if text.starts_with("**") => around("**").map(|length| (Kind::Strong, 2, length)),
        b'*' | b'_' => around(&text[..1])
            .filter(is_alone)
            .map(|length| (Kind::Emphasis, 1, length)),
        _ => None,
    }
}

fn link(text: &str) -> Option<usize> {
    let start = ["https://", "http://"]
        .into_iter()
        .find(|start| text.starts_with(start))?;
    let is_end = |letter: char| letter.is_whitespace() || "<>\"".contains(letter);
    let end = text.find(is_end).unwrap_or(text.len());
    // The end of a sentence isn't a part of it.
    let length = text[..end].trim_end_matches(|letter| "'.,:;!?)]}".contains(letter));
    (length.len() > start.len()).then_some(length.len())
}

fn is_word(letter: char) -> bool {
    letter.is_alphanumeric()
}

fn add_plain(pieces: &mut Vec<Piece>, text: &str, names: &[&str]) {
    let mut add = |kind, text: &str| {
        if !text.is_empty() {
            pieces.push(Piece {
                kind,
                text: text.into(),
            });
        }
    };
    let mut from = 0;
    for (at, _) in text.match_indices('@') {
        let is_in_word = text[..at].chars().next_back().is_some_and(is_word);
        let after = &text[at + 1..];
        let known = names.iter().filter(|name| {
            let rest = after.strip_prefix(**name);
            rest.is_some_and(|rest| !rest.chars().next().is_some_and(is_word))
        });
        // A longer name can begin with a shorter one.
        let name = known.max_by_key(|name| name.len());
        if let Some(name) = name.filter(|_| !is_in_word && at >= from) {
            let end = at + 1 + name.len();
            add(Kind::Text, &text[from..at]);
            add(Kind::Mention, &text[at..end]);
            from = end;
        }
    }
    add(Kind::Text, &text[from..]);
}

/// Without the marks, for one line.
pub fn plain(text: &str) -> String {
    let say = |pieces: Vec<Piece>| -> String { pieces.into_iter().map(|one| one.text).collect() };
    let all = parse(text, &[]).into_iter().map(|block| match block {
        Block::Code(text) => text,
        Block::Paragraph(pieces) | Block::Quote(pieces) => say(pieces),
        Block::List { items, .. } => items.into_iter().map(say).collect::<Vec<_>>().join(", "),
    });
    let all = all.collect::<Vec<_>>().join(" ");
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<(Kind, String)> {
        let blocks = parse(text, &["Zoë", "Zoë Müller"]);
        let [Block::Paragraph(pieces)] = &blocks[..] else {
            panic!("{blocks:?}");
        };
        let pieces = pieces.iter().map(|one| (one.kind, one.text.clone()));
        pieces.collect()
    }

    #[test]
    fn marks_change_how_text_looks() {
        let text = "**Hi** `a*b*` *you*, ~~no~~ see https://a.b/c_d_e. @Zoë Müller!";
        let marked: Vec<_> = pieces(text)
            .into_iter()
            .filter(|(kind, _)| *kind != Kind::Text)
            .collect();
        let expected = [
            (Kind::Strong, "Hi"),
            (Kind::Code, "a*b*"),
            (Kind::Emphasis, "you"),
            (Kind::Struck, "no"),
            (Kind::Link, "https://a.b/c_d_e"),
            (Kind::Mention, "@Zoë Müller"),
        ];
        assert_eq!(marked, expected.map(|(kind, text)| (kind, text.to_owned())));
        for text in [
            "2 * 3 * 4",
            "some_long_name",
            "a@Zoë",
            "** x **",
            "`",
            "https://",
            "é*",
        ] {
            assert_eq!(pieces(text), [(Kind::Text, text.to_owned())]);
        }
    }

    #[test]
    fn blocks_are_apart() {
        let blocks = parse(
            "one\n\n> said\n> more\n- a\n- b\n1. c\n```sh\nls *\n\n```\nend",
            &[],
        );
        let kinds: Vec<u8> = blocks
            .iter()
            .map(|block| match block {
                Block::Paragraph(_) => 0,
                Block::Quote(_) => 1,
                Block::List { is_numbered, items } => {
                    2 + u8::from(*is_numbered) + items.len() as u8
                }
                Block::Code(text) => {
                    assert_eq!(text, "ls *\n");
                    9
                }
            })
            .collect();
        assert_eq!(kinds, [0, 1, 4, 4, 9, 0]);
        assert_eq!(plain("- **a**\n- b\n\nand `c`"), "a, b and c");
    }
}
