//! Keeps the page about messages in `docs/site` in step with the schema and its comments. After changing the
//! schema, run `UPDATE=1 cargo test -p fae-protocol --test documented`.

use std::fmt::Write;
use std::path::Path;

/// A struct or an enum.
struct Part<'a> {
    /// Such as `RecordingsWanted.Search`.
    name: String,
    about: Vec<&'a str>,
    fields: Vec<Field<'a>>,
    is_enum: bool,
    /// Only one of the fields is there at a time.
    is_union: bool,
}

struct Field<'a> {
    name: &'a str,
    /// Groups have none.
    number: Option<u16>,
    kind: &'a str,
    about: Vec<&'a str>,
}

/// Reads what the schema uses of the language.
fn read(schema: &str) -> Vec<Part<'_>> {
    let mut parts: Vec<Part> = Vec::new();
    // The parts that a line is in, from the outermost. A union has the same as its struct.
    let mut open: Vec<usize> = Vec::new();
    let mut before = Vec::new();
    for line in schema.lines().skip(1) {
        let line = line.trim();
        let (code, comment) = line.split_once('#').unwrap_or((line, ""));
        let (code, comment) = (code.trim(), comment.trim());
        if let Some(head) = code.strip_suffix('{') {
            let words: Vec<_> = head.split_whitespace().collect();
            match words[..] {
                [kind @ ("struct" | "enum"), name] => {
                    let outer = open.last().map(|outer| format!("{}.", parts[*outer].name));
                    open.push(parts.len());
                    parts.push(Part {
                        name: outer.unwrap_or_default() + name,
                        about: std::mem::take(&mut before),
                        fields: Vec::new(),
                        is_enum: kind == "enum",
                        is_union: false,
                    });
                }
                ["union"] => {
                    let outer = *open.last().unwrap();
                    parts[outer].is_union = true;
                    open.push(outer);
                }
                [name, ":group"] => {
                    let outer = *open.last().unwrap();
                    let about = Vec::from_iter((!comment.is_empty()).then_some(comment));
                    parts[outer].fields.push(Field {
                        name,
                        number: None,
                        kind: name,
                        about,
                    });
                    open.push(parts.len());
                    parts.push(Part {
                        name: format!("{}.{name}", parts[outer].name),
                        about: Vec::new(),
                        fields: Vec::new(),
                        is_enum: false,
                        is_union: false,
                    });
                }
                _ => panic!("unknown: {line}"),
            }
            continue;
        }
        if code == "}" {
            open.pop();
            continue;
        }
        let Some(part) = open.last().map(|part| &mut parts[*part]) else {
            before = Vec::new();
            continue;
        };
        if let Some(code) = code.strip_suffix(';') {
            let (name, rest) = code.split_once('@').unwrap();
            let (number, kind) = rest.split_once(':').unwrap_or((rest, ""));
            part.fields.push(Field {
                name: name.trim(),
                number: Some(number.trim().parse().unwrap()),
                kind: kind.trim(),
                about: Vec::new(),
            });
        } else {
            assert!(code.is_empty(), "unknown: {line}");
        }
        if !comment.is_empty() {
            let last = part.fields.last_mut();
            last.map_or(&mut part.about, |field| &mut field.about)
                .push(comment);
        }
    }
    parts
}

/// Such as `List(Person)`, with a link to `Person`.
fn linked(kind: &str, inside: &str, names: &[&str]) -> String {
    let inner = kind.strip_prefix("List(").unwrap_or(kind);
    let inner = inner.trim_end_matches(')');
    // Names are looked for from the inside to the outside.
    let mut outer = Some(inside);
    let mut found = None;
    while let Some(name) = outer {
        let full = format!("{name}.{inner}");
        found = found.or(names.contains(&&*full).then_some(full));
        outer = name.rsplit_once('.').map(|(outer, _)| outer);
    }
    let found = found.or(names.contains(&inner).then(|| inner.to_owned()));
    let link = found.map_or(format!("`{inner}`"), |full| {
        let anchor = full.to_lowercase().replace('.', "");
        format!("[`{inner}`](#{anchor})")
    });
    if inner == kind {
        link
    } else {
        format!("List of {link}")
    }
}

fn written(parts: &[Part]) -> String {
    let mut text = String::from(
        "---\ntitle: Messages\ndescription: Every message of the protocol, and its fields.\n\
        sidebar:\n  order: 3\ntableOfContents: false\n---\n\n\
        <!-- Made from crates/fae-protocol/schema/messages.capnp by \
        `UPDATE=1 cargo test -p fae-protocol --test documented`. Don't change it here. -->\n\n\
        [The protocol](/fae/develop/protocol/) explains how these are used. Clients send [`ToServer`](#toserver), \
        and desktops send [`ToClient`](#toclient). All others are parts of these two.\n",
    );
    let names: Vec<&str> = parts.iter().map(|part| &*part.name).collect();
    for part in parts {
        write!(text, "\n## {}\n\n", part.name).unwrap();
        if !part.about.is_empty() {
            write!(text, "{}\n\n", part.about.join(" ")).unwrap();
        }
        if part.is_union {
            text += "Exactly one of these at a time.\n\n";
        }
        if part.fields.is_empty() {
            continue;
        }
        text += if part.is_enum {
            "| Number | Value | Meaning |\n| --- | --- | --- |\n"
        } else {
            "| Number | Name | Type | Meaning |\n| --- | --- | --- | --- |\n"
        };
        for field in &part.fields {
            let about = field.about.join(" ").replace('|', "\\|");
            let number = field
                .number
                .map_or(String::new(), |number| number.to_string());
            write!(text, "| {number} | `{}` |", field.name).unwrap();
            if !part.is_enum {
                write!(text, " {} |", linked(field.kind, &part.name, &names)).unwrap();
            }
            writeln!(text, " {about} |").unwrap();
        }
    }
    text
}

#[test]
fn the_list_of_messages_matches_the_schema() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let schema = std::fs::read_to_string(folder.join("schema/messages.capnp")).unwrap();
    let new = written(&read(&schema));
    let kept = folder.join("../../docs/site/src/content/docs/develop/messages.md");
    if std::env::var_os("UPDATE").is_some() {
        std::fs::write(kept, new).unwrap();
    } else {
        let kept = std::fs::read_to_string(kept).unwrap_or_default();
        assert!(new == kept, "it is out of date");
    }
}
