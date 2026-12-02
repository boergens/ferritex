//! Terminal and log output, following TeX's printing rules (`tex.web` §54–§71):
//! two independent streams with their own column counters, lines broken after
//! `max_print_line` characters, `print_nl` starting a new line only when the
//! current one is not empty.

/// TeX Live's default `max_print_line` (texmf.cnf).
pub const MAX_PRINT_LINE: usize = 79;

/// Where a piece of output goes (TeX's `selector`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selector {
    TermAndLog,
    LogOnly,
    TermOnly,
}

#[derive(Clone, Debug)]
pub struct Transcript {
    term: String,
    log: String,
    term_offset: usize,
    file_offset: usize,
    max_print_line: usize,
}

impl Default for Transcript {
    fn default() -> Self {
        Self {
            term: String::new(),
            log: String::new(),
            term_offset: 0,
            file_offset: 0,
            max_print_line: MAX_PRINT_LINE,
        }
    }
}

impl Transcript {
    pub fn new() -> Self {
        Self::default()
    }

    /// TeX Live reads `max_print_line` from texmf.cnf or the environment; values below
    /// 60 are raised to 60 as in web2c.
    pub fn set_max_print_line(&mut self, n: usize) {
        self.max_print_line = n.max(60);
    }

    pub fn max_print_line(&self) -> usize {
        self.max_print_line
    }

    /// Everything printed to the terminal so far.
    pub fn terminal(&self) -> &str {
        &self.term
    }

    /// Everything printed to the log so far.
    pub fn log(&self) -> &str {
        &self.log
    }

    pub fn term_offset(&self) -> usize {
        self.term_offset
    }

    pub fn file_offset(&self) -> usize {
        self.file_offset
    }

    fn to_term(sel: Selector) -> bool {
        matches!(sel, Selector::TermAndLog | Selector::TermOnly)
    }

    fn to_log(sel: Selector) -> bool {
        matches!(sel, Selector::TermAndLog | Selector::LogOnly)
    }

    /// `print_ln`: end the current line on the selected streams.
    pub fn print_ln(&mut self, sel: Selector) {
        if Self::to_term(sel) {
            self.term.push('\n');
            self.term_offset = 0;
        }
        if Self::to_log(sel) {
            self.log.push('\n');
            self.file_offset = 0;
        }
    }

    /// `print_char` for one character, breaking lines at `MAX_PRINT_LINE`.
    pub fn print_char(&mut self, sel: Selector, c: char) {
        if c == '\n' {
            self.print_ln(sel);
            return;
        }
        if Self::to_term(sel) {
            self.term.push(c);
            self.term_offset += 1;
            if self.term_offset == self.max_print_line {
                self.term.push('\n');
                self.term_offset = 0;
            }
        }
        if Self::to_log(sel) {
            self.log.push(c);
            self.file_offset += 1;
            if self.file_offset == self.max_print_line {
                self.log.push('\n');
                self.file_offset = 0;
            }
        }
    }

    pub fn print(&mut self, sel: Selector, s: &str) {
        for c in s.chars() {
            self.print_char(sel, c);
        }
    }

    /// `print_nl`: start a new line if the current one is not empty, then print `s`.
    pub fn print_nl(&mut self, sel: Selector, s: &str) {
        let need = (Self::to_term(sel) && self.term_offset > 0)
            || (Self::to_log(sel) && self.file_offset > 0);
        if need {
            self.print_ln(sel);
        }
        self.print(sel, s);
    }

    /// `\message{s}` (§1280): a space separates it from earlier text on the same line,
    /// and it starts a new line if it would not fit on the current one.
    pub fn message(&mut self, s: &str) {
        let len = s.chars().count();
        if self.term_offset + len > self.max_print_line - 2 {
            self.print_ln(Selector::TermAndLog);
        } else if self.term_offset > 0 || self.file_offset > 0 {
            self.print_char(Selector::TermAndLog, ' ');
        }
        self.print(Selector::TermAndLog, s);
    }

    /// Output of `\write` to the terminal or log (§1370): own line, then `print_ln`.
    pub fn write_line(&mut self, sel: Selector, s: &str) {
        self.print_nl(sel, "");
        self.print(sel, s);
        self.print_ln(sel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_share_a_line_until_it_is_full() {
        let mut t = Transcript::new();
        t.message("one");
        t.message("two");
        assert_eq!(t.terminal(), "one two");
        let long = "x".repeat(76);
        t.message(&long);
        assert_eq!(t.terminal(), format!("one two\n{long}"));
    }

    #[test]
    fn long_output_wraps_at_max_print_line() {
        let mut t = Transcript::new();
        t.print(Selector::TermAndLog, &"a".repeat(80));
        assert_eq!(t.terminal(), format!("{}\na", "a".repeat(79)));
        assert_eq!(t.log(), t.terminal());
    }

    #[test]
    fn write_line_starts_on_a_fresh_line_and_log_only_skips_terminal() {
        let mut t = Transcript::new();
        t.message("m");
        t.write_line(Selector::TermAndLog, "w");
        t.write_line(Selector::LogOnly, "hidden");
        assert_eq!(t.terminal(), "m\nw\n");
        assert_eq!(t.log(), "m\nw\nhidden\n");
    }
}
