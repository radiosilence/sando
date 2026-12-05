//! What `sdo` says on stderr, in cargo's form: a verb right-aligned in twelve
//! columns, then what it is about, so its lines read like those of the tool
//! it sits beside. Output from a step or the app is labelled the same way,
//! dimmed, so it is clear whose a line is.
//!
//! Colour is used on a terminal, unless `NO_COLOR` is set.

use std::fmt::Display;
use std::io::{IsTerminal as _, Write as _};
use std::sync::OnceLock;

use clap::builder::styling::{AnsiColor, Style};

fn colour() -> bool {
    static COLOUR: OnceLock<bool> = OnceLock::new();
    *COLOUR
        .get_or_init(|| std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none())
}

fn paint(style: Style) -> Style {
    if colour() { style } else { Style::new() }
}

/// `     Serving http://127.0.0.1:3000`: something done or under way.
pub fn say(verb: &str, message: impl Display) {
    let style = paint(Style::new().bold().fg_color(Some(AnsiColor::Green.into())));
    eprintln!("{style}{verb:>12}{style:#} {message}");
}

/// `warning: …`: something to know that stops nothing.
pub fn warn(message: impl Display) {
    let style = paint(Style::new().bold().fg_color(Some(AnsiColor::Yellow.into())));
    eprintln!("{style}warning{style:#}: {message}");
}

/// `error: …`: something that failed.
pub fn error(message: impl Display) {
    let style = paint(Style::new().bold().fg_color(Some(AnsiColor::Red.into())));
    eprintln!("{style}error{style:#}: {message}");
}

/// One line of a step's or the app's output, after its name: `tailwind │ Done
/// in 5ms`. A blank line is left out, since a tool's spacing means nothing
/// among others' lines. The line goes to stderr whichever stream it came
/// from, so the labelled lines keep their order.
pub fn labelled(label: &str, line: &str) {
    let line = line.trim_end_matches(['\n', '\r']);
    if line.trim().is_empty() {
        return;
    }
    let style = paint(Style::new().dimmed());
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{style}{label:>12} │{style:#} {line}");
}

/// `count` and the noun for it: `1 literal edit`, `3 literal edits`.
pub fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}
