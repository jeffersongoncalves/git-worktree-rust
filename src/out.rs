//! Terminal output shaped like Laravel's console components (INFO/WARN/ERROR
//! lines, tasks) and Symfony's table, so `git-worktree` prints what the PHP
//! version printed. Colours only on a terminal, and never with NO_COLOR.

use std::cell::Cell;
use std::io::{BufRead, IsTerminal, Write};

pub struct Out {
    color: bool,
    width: usize,
    /// Trailing newlines written so far (Laravel's newLinesWritten): a
    /// component adds only the blank lines needed for one empty line above it.
    newlines: Cell<usize>,
}

const RESET: &str = "\x1b[0m";

const TAGS: [(&str, &str); 6] = [
    ("<comment>", "\x1b[33m"),
    ("</comment>", RESET),
    ("<fg=green>", "\x1b[32m"),
    ("<fg=red>", "\x1b[31m"),
    ("<fg=yellow>", "\x1b[33m"),
    ("</>", RESET),
];

impl Out {
    pub fn new() -> Self {
        let color = std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
            && enable_ansi();
        let width = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.parse().ok())
            .or_else(|| terminal_size::terminal_size().map(|(w, _)| w.0 as usize))
            .unwrap_or(80);
        Self {
            color,
            width,
            newlines: Cell::new(1),
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}{RESET}")
        } else {
            s.to_string()
        }
    }

    /// Render `<comment>` and `<fg=...>` highlights.
    fn markup(&self, s: &str) -> String {
        TAGS.iter().fold(s.to_string(), |s, (tag, code)| {
            s.replace(tag, if self.color { code } else { "" })
        })
    }

    /// `$this->line()`.
    pub fn line(&self, message: &str) {
        println!("{}", self.markup(message));
        self.newlines.set(1);
    }

    /// `$this->newLine()`.
    pub fn newline(&self) {
        println!();
        self.newlines.set(self.newlines.get() + 1);
    }

    /// Something else wrote to the terminal (a child process).
    pub fn reset(&self) {
        let _ = std::io::stdout().flush();
        self.newlines.set(1);
    }

    fn component(&self, label: &str, code: &str, message: &str) {
        // Termwind renders components as HTML: runs of spaces collapse to one.
        let mut message =
            message
                .split(' ')
                .filter(|w| !w.is_empty())
                .fold(String::new(), |acc, w| {
                    if acc.is_empty() {
                        w.into()
                    } else {
                        acc + " " + w
                    }
                });
        if !message.ends_with(['.', '?', '!', ':']) {
            message.push('.');
        }
        println!(
            "{}  {} {}\n",
            "\n".repeat(2usize.saturating_sub(self.newlines.get())),
            self.paint(code, &format!(" {label} ")),
            self.markup(&message)
        );
        self.newlines.set(2);
    }

    pub fn info(&self, message: &str) {
        self.component("INFO", "44;37", message);
    }

    pub fn warn(&self, message: &str) {
        self.component("WARN", "43;30", message);
    }

    pub fn error(&self, message: &str) {
        self.component("ERROR", "41;37", message);
    }

    /// `$this->components->task($description)` without a callback:
    /// `  description ........ DONE`.
    pub fn done(&self, description: &str) {
        let description = description
            .strip_suffix(['.', '?', '!', ':'])
            .unwrap_or(description);
        let dots = self
            .width
            .min(150)
            .saturating_sub(len(&plain(description)) + 10);
        self.line(&format!(
            "  {description} {} {}",
            self.paint("90", &".".repeat(dots)),
            self.paint("1;32", "DONE")
        ));
    }

    /// Symfony console table, default style; markup in cells doesn't count
    /// towards the column width.
    pub fn table(&self, headers: &[&str], rows: &[Vec<String>]) {
        let widths: Vec<usize> = (0..headers.len())
            .map(|i| {
                rows.iter()
                    .map(|r| len(&plain(&r[i])))
                    .chain([len(headers[i])])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let border = widths.iter().fold("+".to_string(), |acc, w| {
            format!("{acc}{}+", "-".repeat(w + 2))
        });
        let row = |cells: Vec<String>, header: bool| {
            cells
                .iter()
                .zip(&widths)
                .fold("|".to_string(), |acc, (cell, w)| {
                    let pad = " ".repeat(w - len(&plain(cell)));
                    let cell = if header {
                        self.paint("32", cell)
                    } else {
                        self.markup(cell)
                    };
                    format!("{acc} {cell}{pad} |")
                })
        };
        println!("{border}");
        println!(
            "{}",
            row(headers.iter().map(|h| h.to_string()).collect(), true)
        );
        println!("{border}");
        for r in rows {
            println!("{}", row(r.clone(), false));
        }
        println!("{border}");
        self.newlines.set(1);
    }

    /// Symfony's confirmation question: Enter takes the default, any answer
    /// starting with `y` is yes.
    pub fn confirm(&self, question: &str, default: bool) -> bool {
        println!(
            "\n {} (yes/no) [{}]:",
            self.paint("32", question),
            self.paint("33", if default { "yes" } else { "no" })
        );
        print!(" > ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        let read = std::io::stdin().lock().read_line(&mut answer).unwrap_or(0);
        println!();
        self.newlines.set(2);
        let answer = answer.trim();
        if read == 0 || answer.is_empty() {
            return default;
        }
        answer.to_lowercase().starts_with('y')
    }
}

/// Text without its markup tags, for width calculations.
pub fn plain(s: &str) -> String {
    TAGS.iter()
        .fold(s.to_string(), |s, (tag, _)| s.replace(tag, ""))
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Colours need virtual-terminal processing on the Windows console.
#[cfg(windows)]
fn enable_ansi() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    // SAFETY: plain console API calls on this process's own stdout handle.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_ansi() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_ignores_markup_in_widths() {
        assert_eq!(plain("<fg=red>not merged</>"), "not merged");
        assert_eq!(plain("<comment>x</comment>"), "x");
    }
}
