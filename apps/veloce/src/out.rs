//! Readable terminal output: the symbols ✓ ! ✗, colors, aligned columns.
//!
//! Color only goes to a terminal, and never when `NO_COLOR` is set and not
//! empty. The symbols and the columns are always there; the text of each
//! command is its own, in its language. `--json` never comes through here.

use std::ffi::OsStr;
use std::io::IsTerminal as _;

/// How a line is to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// ✓ in green.
    Ok,
    /// ! in yellow.
    Warn,
    /// ✗ in red.
    Fail,
}

/// With or without color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    color: bool,
}

/// Color is allowed on a terminal, unless `NO_COLOR` holds something.
fn color_allowed(terminal: bool, no_color: Option<&OsStr>) -> bool {
    terminal && no_color.is_none_or(OsStr::is_empty)
}

impl Style {
    /// For what goes to stdout now.
    pub fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR");
        Self {
            color: color_allowed(std::io::stdout().is_terminal(), no_color.as_deref()),
        }
    }

    #[cfg(test)]
    pub const fn plain() -> Self {
        Self { color: false }
    }

    #[cfg(test)]
    pub const fn colored() -> Self {
        Self { color: true }
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    /// `✓`, `!` or `✗`.
    pub fn symbol(self, tone: Tone) -> String {
        match tone {
            Tone::Ok => self.paint("32", "✓"),
            Tone::Warn => self.paint("33", "!"),
            Tone::Fail => self.paint("31", "✗"),
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }
}

/// Columns a text takes on screen: escape sequences take none, nor do the
/// combining accents; each other character takes one.
pub fn width(text: &str) -> usize {
    let mut width = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            // Up to the final byte of the sequence.
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else if !('\u{300}'..='\u{36f}').contains(&c) {
            width += 1;
        }
    }
    width
}

/// Rows of cells, one line each. A column is as wide as its longest cell, and
/// two spaces apart from the next; the last one is not padded.
pub fn table<S: AsRef<str>>(rows: &[Vec<S>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|i| {
            rows.iter()
                .filter_map(|row| row.get(i))
                .map(|cell| width(cell.as_ref()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            let cell = cell.as_ref();
            line.push_str(cell);
            if i + 1 < row.len() {
                let pad = widths[i].saturating_sub(width(cell));
                line.extend(std::iter::repeat_n(' ', pad + 2));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_ansi(text: &str) -> bool {
        text.contains('\x1b')
    }

    #[test]
    fn color_needs_a_terminal_and_an_unset_or_empty_no_color() {
        assert!(color_allowed(true, None));
        assert!(color_allowed(true, Some(OsStr::new(""))));
        assert!(!color_allowed(true, Some(OsStr::new("1"))));
        assert!(!color_allowed(true, Some(OsStr::new("0"))));
        assert!(!color_allowed(false, None));
        assert!(!color_allowed(false, Some(OsStr::new(""))));
    }

    #[test]
    fn a_plain_style_writes_no_escape_code() {
        let style = Style::plain();
        for tone in [Tone::Ok, Tone::Warn, Tone::Fail] {
            assert!(!has_ansi(&style.symbol(tone)));
        }
        assert_eq!(style.symbol(Tone::Ok), "✓");
        assert_eq!(style.symbol(Tone::Warn), "!");
        assert_eq!(style.symbol(Tone::Fail), "✗");
        assert_eq!(style.bold("x"), "x");
        assert_eq!(style.dim("x"), "x");
    }

    #[test]
    fn a_colored_style_closes_what_it_opens() {
        let style = Style::colored();
        assert_eq!(style.symbol(Tone::Ok), "\x1b[32m✓\x1b[0m");
        assert_eq!(style.symbol(Tone::Warn), "\x1b[33m!\x1b[0m");
        assert_eq!(style.symbol(Tone::Fail), "\x1b[31m✗\x1b[0m");
        assert_eq!(style.bold("x"), "\x1b[1mx\x1b[0m");
    }

    #[test]
    fn width_counts_characters_not_bytes() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("été"), 3);
        assert_eq!(width("✓"), 1);
        assert_eq!(width("日本"), 2);
        // `e` and a combining acute accent: one column.
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width(""), 0);
    }

    #[test]
    fn width_ignores_escape_codes() {
        assert_eq!(width("\x1b[1;32mété\x1b[0m"), 3);
        assert_eq!(width(&Style::colored().symbol(Tone::Fail)), 1);
        // A lone escape character is one column, not the rest of the text.
        assert_eq!(width("a\x1bb"), 3);
    }

    #[test]
    fn columns_line_up_with_accents_and_multibyte_characters() {
        let rows = vec![
            vec!["été", "un"],
            vec!["a", "deux"],
            vec!["ñandú", "trois"],
            vec!["✓✓", "x"],
        ];
        let text = table(&rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            ["été    un", "a      deux", "ñandú  trois", "✓✓     x"]
        );
        // The second column starts at the same screen column on each line.
        for line in lines {
            let first: String = line.chars().take(7).collect();
            assert_eq!(width(&first), 7, "{line}");
            assert_ne!(line.chars().nth(7), Some(' '), "{line}");
        }
    }

    #[test]
    fn colored_cells_align_like_plain_ones() {
        let render = |s: Style| {
            let rows = vec![
                vec![s.symbol(Tone::Ok), s.bold("é"), "x".to_owned()],
                vec![s.symbol(Tone::Fail), s.bold("long"), "y".to_owned()],
            ];
            table(&rows)
        };
        let strip = |text: String| {
            let mut out = String::new();
            let mut skipping = false;
            for c in text.chars() {
                match (skipping, c) {
                    (_, '\x1b') => skipping = true,
                    (true, 'm') => skipping = false,
                    (false, c) => out.push(c),
                    _ => {}
                }
            }
            out
        };
        assert_eq!(strip(render(Style::colored())), render(Style::plain()));
        assert!(!has_ansi(&render(Style::plain())));
    }

    #[test]
    fn the_last_column_is_not_padded_and_empty_cells_keep_the_others_in_place() {
        let rows = vec![vec!["a", "", "end"], vec!["bbb", "m", ""]];
        assert_eq!(table(&rows), "a       end\nbbb  m\n");
        assert_eq!(table::<&str>(&[]), "");
    }

    #[test]
    fn rows_of_different_lengths_are_accepted() {
        let rows = vec![vec!["a"], vec!["bb", "c"]];
        assert_eq!(table(&rows), "a\nbb  c\n");
    }
}
