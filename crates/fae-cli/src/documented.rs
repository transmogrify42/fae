//! Keeps the page about commands in `docs/site` in step with the program, and checks the commands in
//! all others. After changing a command, run `UPDATE=1 cargo test -p fae-cli documented`.

use crate::{Cli, arguments};
use clap::{Arg, Command, CommandFactory, Parser};
use std::ffi::OsString;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

const PAGES: &str = "../../docs/site/src/content/docs";

fn sentence(text: &str) -> String {
    let text = text.trim_end_matches('.').replace('<', "\\<");
    text + "."
}

fn about(arg: &Arg) -> String {
    let help = arg.get_long_help().or(arg.get_help());
    let mut text = help.map(ToString::to_string).unwrap_or_default();
    let mut more = String::new();
    // Many say this themselves, in words.
    if let Some(at) = text.find(" [default: ") {
        more = format!(" Default: {}.", text[at + 11..].trim_end_matches(']'));
        text.truncate(at);
    } else if arg.get_action().takes_values()
        && let [value, ..] = arg.get_default_values()
    {
        more = format!(" Default: `{}`.", value.to_string_lossy());
    }
    let values = arg.get_possible_values();
    if !values.is_empty() && arg.get_action().takes_values() && !arg.is_hide_possible_values_set() {
        let names: Vec<_> = (values.iter())
            .map(|value| format!("`{}`", value.get_name()))
            .collect();
        write!(more, " One of {}.", names.join(", ")).unwrap();
    }
    (sentence(&text) + &more)
        .replace('|', "\\|")
        .replace('\n', " ")
}

fn write_command(text: &mut String, name: &str, command: &Command) {
    let about = command.get_long_about().or(command.get_about());
    let about = about.map(ToString::to_string).unwrap_or_default();
    let about: Vec<_> = about.split("\n\n").map(sentence).collect();
    let about = about.join(" ").replace('\n', " ");
    write!(text, "\n## {name}\n\n{about}\n").unwrap();
    let mut commands = command
        .get_subcommands()
        .filter(|one| !one.is_hide_set() && one.get_name() != "help")
        .peekable();
    if commands.peek().is_some() {
        for command in commands {
            write_command(text, &format!("{name} {}", command.get_name()), command);
        }
        return;
    }
    let mut usage = command.clone().bin_name(name).render_usage().to_string();
    usage = usage.replace("Usage: ", "");
    write!(text, "\n```sh\n{usage}\n```\n").unwrap();
    let shown =
        |arg: &&Arg| !arg.is_hide_set() && !["help", "version"].contains(&arg.get_id().as_str());
    let mut args = command.get_arguments().filter(shown).peekable();
    if args.peek().is_some() {
        *text += "\n| Argument | Meaning |\n| --- | --- |\n";
    }
    for arg in args {
        let name = arg.to_string().replace('|', "\\|");
        writeln!(text, "| `{name}` | {} |", self::about(arg)).unwrap();
    }
}

fn page() -> String {
    let mut text = String::from(
        "---\ntitle: Commands\ndescription: Every command of fae, and its options.\n\
        tableOfContents:\n  maxHeadingLevel: 2\n---\n\n\
        <!-- Made by `UPDATE=1 cargo test -p fae-cli documented`. Don't change it here. -->\n\n\
        In a terminal, you do everything with the command `fae`. This page lists all its commands and \
        options. You get the same text for one command with `--help`, such as `fae start --help`.\n\n\
        `fae` without a command opens the app with the computers that you have connected to before. \
        `fae server:work` is short for `fae connect server:work`.\n\n\
        Many commands need to know which virtual desktop you mean. Use its name or its number, such as \
        `work` or `32`.\n",
    );
    let mut all = Cli::command();
    all.build();
    for command in all.get_subcommands() {
        if !command.is_hide_set() && command.get_name() != "help" {
            write_command(&mut text, &format!("fae {}", command.get_name()), command);
        }
    }
    text
}

fn pages(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap();
    entries
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pages(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

/// What a shell makes of a line, as far as the examples need it.
fn words(line: &str) -> Vec<OsString> {
    let mut words = vec![String::new()];
    let mut quote = None;
    for letter in line.chars() {
        match (letter, quote) {
            ('#', None) if words.last().unwrap().is_empty() => break,
            ('\'' | '"', None) => quote = Some(letter),
            (_, Some(open)) if letter == open => quote = None,
            (' ', None) => words.push(String::new()),
            _ => words.last_mut().unwrap().push(letter),
        }
    }
    words.retain(|word| !word.is_empty());
    words.into_iter().map(OsString::from).collect()
}

#[test]
fn the_page_about_commands_is_up_to_date() {
    let kept = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(PAGES)
        .join("reference/commands.md");
    let new = page();
    if std::env::var_os("UPDATE").is_some() {
        fs::write(kept, new).unwrap();
    } else {
        let kept = fs::read_to_string(kept).unwrap_or_default();
        assert!(new == kept, "it is out of date");
    }
}

#[test]
fn examples_are_commands_that_exist() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGES);
    let mut checked = 0;
    for page in pages(&folder) {
        if page.ends_with("reference/commands.md") {
            continue;
        }
        let text = fs::read_to_string(&page).unwrap().replace("\\\n", " ");
        // Every other part is code.
        for code in text.split("```").skip(1).step_by(2) {
            // One example makes a command of its own that is called like ours.
            if !code.starts_with("sh") || code.contains("fae() {") {
                continue;
            }
            for line in code.lines() {
                // After the last `;`, and before a pipe to another program.
                let line = line.rsplit("; ").next().unwrap().trim();
                let line = line.split(" | ").find(|part| part.contains("fae "));
                let line = line.map(|line| line.strip_prefix("sudo ").unwrap_or(line));
                let Some(line) = line.filter(|line| line.starts_with("fae ")) else {
                    continue;
                };
                checked += 1;
                if let Err(problem) = Cli::try_parse_from(arguments(words(line).into_iter())) {
                    panic!("{}: {line}\n{problem}", page.display());
                }
            }
        }
    }
    assert!(checked > 40, "only {checked}");
}
