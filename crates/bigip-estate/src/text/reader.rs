// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use crate::Error;

/// A word of a statement, without its quotes.
#[derive(Clone, Debug)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) line: usize,
}

impl Word {
    pub(super) fn fail<T>(&self, message: impl Into<String>) -> Result<T, Error> {
        fail(self.line, message)
    }
}

fn fail<T>(line: usize, message: impl Into<String>) -> Result<T, Error> {
    Err(Error::Text {
        line,
        message: message.into(),
    })
}

/// Splits text into words with the rules of Tcl.
pub(super) struct Reader<'a> {
    rest: &'a str,
    line: usize,
    /// A list has no comments, and `;`, `$` and `[` have no meaning in it.
    is_list: bool,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\x0b' | '\x0c')
}

impl<'a> Reader<'a> {
    pub(super) fn script(text: &'a str, line: usize) -> Self {
        Self {
            rest: text,
            line,
            is_list: false,
        }
    }

    pub(super) fn list(text: &'a str, line: usize) -> Self {
        Self {
            rest: text,
            line,
            is_list: true,
        }
    }

    /// All words of a list.
    pub(super) fn all(mut self) -> Result<Vec<String>, Error> {
        let mut words = Vec::new();
        while let Some(line) = self.statement()? {
            words.extend(line.into_iter().map(|word| word.text));
        }
        Ok(words)
    }

    /// The words of the next statement, or `None` at the end.
    pub(super) fn statement(&mut self) -> Result<Option<Vec<Word>>, Error> {
        let mut words = Vec::new();
        while let Some(c) = self.peek() {
            let line = self.line;
            if is_space(c) {
                self.next();
            } else if self.ends_statement(c) {
                self.next();
                if !words.is_empty() {
                    return Ok(Some(words));
                }
            } else if self.rest.starts_with("\\\n") {
                self.next();
                self.next();
            } else if c == '#' && words.is_empty() && !self.is_list {
                self.skip_comment();
            } else {
                let text = match c {
                    '{' => self.braces()?,
                    '"' => self.quotes()?,
                    _ => self.bare()?,
                };
                words.push(Word { text, line });
            }
        }
        Ok((!words.is_empty()).then_some(words))
    }

    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.rest = &self.rest[c.len_utf8()..];
        self.line += usize::from(c == '\n');
        Some(c)
    }

    fn ends_statement(&self, c: char) -> bool {
        c == '\n' || (c == ';' && !self.is_list)
    }

    /// A `\` at the end of the line continues the comment, as in Tcl.
    fn skip_comment(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            if self.next() == Some('\\') {
                self.next();
            }
        }
    }

    fn braces(&mut self) -> Result<String, Error> {
        let line = self.line;
        self.next();
        let start = self.rest;
        let mut depth = 1;
        while let Some(c) = self.next() {
            match c {
                '\\' => {
                    self.next();
                }
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let length = start.len() - self.rest.len() - 1;
                self.end_of_word('}')?;
                return Ok(start[..length].to_owned());
            }
        }
        fail(line, "a { has no }")
    }

    fn quotes(&mut self) -> Result<String, Error> {
        let line = self.line;
        self.next();
        let text = self.characters(|c| c == '"')?;
        if self.next().is_none() {
            return fail(line, "a \" has no end");
        }
        self.end_of_word('"')?;
        Ok(text)
    }

    fn bare(&mut self) -> Result<String, Error> {
        let is_list = self.is_list;
        self.characters(|c| is_space(c) || c == '\n' || (c == ';' && !is_list))
    }

    fn characters(&mut self, is_end: impl Fn(char) -> bool) -> Result<String, Error> {
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if is_end(c) || (self.rest.starts_with("\\\n") && is_end('\n')) {
                break;
            }
            self.next();
            match c {
                '$' | '[' if !self.is_list => {
                    let message = "this text is a Tcl program, so it needs a Tcl interpreter";
                    return fail(self.line, message);
                }
                '\\' => text.extend(self.escape()?),
                c => text.push(c),
            }
        }
        Ok(text)
    }

    /// The character after a `\`.
    fn escape(&mut self) -> Result<Option<char>, Error> {
        Ok(match self.next() {
            Some('n') => Some('\n'),
            Some('t') => Some('\t'),
            Some('r') => Some('\r'),
            // The line continues, and one space replaces the indentation.
            Some('\n') => {
                while self.peek().is_some_and(|c| c == ' ' || c == '\t') {
                    self.next();
                }
                Some(' ')
            }
            Some(c) if c.is_ascii_digit() || "abfvxuU".contains(c) => {
                return fail(
                    self.line,
                    format!("\\{c} is not possible; use the character"),
                );
            }
            Some(c) => Some(c),
            None => return fail(self.line, "a \\ has nothing after it"),
        })
    }

    fn end_of_word(&self, end: char) -> Result<(), Error> {
        match self.peek() {
            Some(c)
                if !is_space(c) && !self.ends_statement(c) && !self.rest.starts_with("\\\n") =>
            {
                fail(self.line, format!("{c:?} cannot come directly after {end}"))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Result<Vec<Vec<String>>, Error> {
        let mut reader = Reader::script(text, 1);
        let mut all = Vec::new();
        while let Some(words) = reader.statement()? {
            all.push(words.into_iter().map(|word| word.text).collect());
        }
        Ok(all)
    }

    #[test]
    fn text_has_the_statements_of_tcl() {
        let text =
            "a b;c \"d e\" {f {g} h} # i\n# a comment \\\n continues\n\nj \\\n  k\\ l \"m\\\n  n\"";
        let expected: [&[&str]; 3] = [
            &["a", "b"],
            &["c", "d e", "f {g} h", "#", "i"],
            &["j", "k l", "m n"],
        ];
        assert_eq!(words(text).unwrap(), expected);
    }

    #[test]
    fn a_fault_gives_its_line() {
        let faults = [
            ("a\nb {c\nd", 2, "a { has no }"),
            ("a \"b", 1, "a \" has no end"),
            ("a {b}c", 1, "'c' cannot come directly after }"),
            ("a\n\nb $c", 3, "Tcl program"),
            ("a [b]", 1, "Tcl program"),
            ("a \\x41", 1, "\\x is not possible"),
            ("a \\", 1, "nothing after it"),
        ];
        for (text, expected, part) in faults {
            match words(text) {
                Err(Error::Text { line, message }) => {
                    assert_eq!(line, expected, "{text:?}");
                    assert!(message.contains(part), "{text:?} gives {message:?}");
                }
                other => panic!("{text:?} gives {other:?}"),
            }
        }
    }

    #[test]
    fn a_list_has_no_comments_and_no_commands() {
        let words = Reader::list("#a $b\n[c] d;e {f g}", 1).all().unwrap();
        assert_eq!(words, ["#a", "$b", "[c]", "d;e", "f g"]);
    }
}
