// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Quotes of tmsh, and of the shell that starts tmsh.
//!
//! tmsh reads each argument of its process as source text. Thus a word has the
//! quotes of tmsh first, and then the quotes of the shell. The form `tmsh -c` is
//! different: there, tmsh ends a command at a `;` also in quotes.

use std::borrow::Cow;

use bigip_model::secret::SecretToken;
use serde::{Deserialize, Serialize};

/// A part of a tmsh command after the component and the name.
///
/// The driver puts the necessary quotes around a word. Thus a word is always
/// one value, also if it contains a space, a brace or a `;`.
///
/// tmsh has two special words. `none` removes a value, also in quotes, so tmsh
/// cannot set a text to `none`. A word such as `add` or `{` has its special
/// meaning only where tmsh expects it, and a brace only as a [`Argument::Block`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Argument {
    /// A name, an option or a value.
    Word(String),
    /// A list or a group of settings, which tmsh has in braces.
    Block(Vec<Argument>),
    /// Stands for the value after an option such as `password`. The
    /// [`Writer`](super::Writer) gets the value immediately before it sends the
    /// command.
    ///
    /// Make sure that the component has the option. tmsh writes the value of an
    /// unknown option in clear to the logs of the device.
    /// [`Writer::write_secret`](super::Writer::write_secret) does this check.
    Secret(SecretToken),
}

impl Argument {
    /// Returns the arguments in braces.
    ///
    /// ```
    /// use bigip_device::managed::tmsh::Argument;
    ///
    /// let block = Argument::block(["/Common/http", "/Common/https"]);
    /// assert_eq!(block, Argument::Block(vec!["/Common/http".into(), "/Common/https".into()]));
    /// ```
    #[must_use]
    pub fn block(arguments: impl IntoIterator<Item = impl Into<Self>>) -> Self {
        Self::Block(arguments.into_iter().map(Into::into).collect())
    }

    pub(super) fn write(&self, words: &mut Vec<String>) {
        match self {
            Self::Word(word) => words.push(quoted(word)),
            Self::Block(arguments) => {
                words.push("{".into());
                for argument in arguments {
                    argument.write(words);
                }
                words.push("}".into());
            }
            // A command checks that it has no token before it writes its words.
            Self::Secret(_) => {}
        }
    }

    /// Returns the first token in the argument.
    pub(super) fn token(&self) -> Option<&SecretToken> {
        match self {
            Self::Word(_) => None,
            Self::Block(arguments) => arguments.iter().find_map(Self::token),
            Self::Secret(token) => Some(token),
        }
    }

    /// Returns true if a word in the argument agrees with the test.
    pub(super) fn any(&self, test: &impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Word(word) => test(word),
            Self::Block(arguments) => arguments.iter().any(|argument| argument.any(test)),
            Self::Secret(_) => false,
        }
    }
}

impl From<&str> for Argument {
    fn from(word: &str) -> Self {
        Self::Word(word.into())
    }
}

impl From<String> for Argument {
    fn from(word: String) -> Self {
        Self::Word(word)
    }
}

impl From<SecretToken> for Argument {
    fn from(token: SecretToken) -> Self {
        Self::Secret(token)
    }
}

impl From<Vec<Self>> for Argument {
    fn from(arguments: Vec<Self>) -> Self {
        Self::Block(arguments)
    }
}

/// Returns true if neither tmsh nor the shell gives the text a special meaning.
fn is_plain(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./:%,+=@".contains(&byte))
}

/// Returns the word with the quotes of tmsh, if it needs them. The text reader
/// has the one implementation, so its reader gets the same word back.
pub(super) fn quoted(word: &str) -> String {
    bigip_conf_tree::objects::quote(word).into_owned()
}

/// Returns the word with the quotes of the shell, if it needs them.
fn for_shell(word: &str) -> Cow<'_, str> {
    if is_plain(word) {
        return word.into();
    }
    format!("'{}'", word.replace('\'', r"'\''")).into()
}

/// Returns the shell command that starts tmsh with these words.
pub(super) fn shell_command(words: &[String]) -> String {
    words.iter().fold("tmsh -q".into(), |command, word| {
        command + " " + &for_shell(word)
    })
}

/// Returns the words as one line for the input of tmsh. tmsh ends a command at
/// the end of a line, also in quotes.
pub(super) fn input_line(words: &[String]) -> Option<String> {
    let line = words.join(" ");
    (!line.contains(['\n', '\r'])).then_some(line)
}

/// Returns true if the words keep their meaning in `tmsh -c`.
pub(super) fn fits_command_option(words: &[String]) -> bool {
    words.iter().all(|word| {
        matches!(word.as_str(), "{" | "}")
            || !word.contains(|character: char| {
                character.is_control() || ";#{}'|\\".contains(character)
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(argument: impl Into<Argument>) -> String {
        let mut words = Vec::new();
        argument.into().write(&mut words);
        shell_command(&words)
    }

    #[test]
    fn a_word_gets_the_quotes_of_tmsh_and_of_the_shell() {
        for (word, expected) in [
            ("/Common/web%2.8443", "/Common/web%2.8443"),
            ("", r#"'""'"#),
            ("a b", r#"'"a b"'"#),
            ("a;b", r#"'"a;b"'"#),
            (r#"say "hi""#, r#"'"say \"hi\""'"#),
            (r"C:\x", r#"'"C:\\x"'"#),
            ("it's", r#"'"it'\''s"'"#),
            ("$(reboot)", r#"'"$(reboot)"'"#),
            ("{", r#"'"{"'"#),
            ("two\nlines", "'\"two\nlines\"'"),
        ] {
            assert_eq!(command(word), format!("tmsh -q {expected}"), "{word}");
        }
    }

    #[test]
    fn only_a_block_makes_braces() {
        let members = Argument::block([
            Argument::from("192.0.2.1:80"),
            Argument::block(["description", "}"]),
        ]);
        assert_eq!(
            command(members),
            r#"tmsh -q '{' 192.0.2.1:80 '{' description '"}"' '}' '}'"#
        );
    }

    #[test]
    fn a_line_break_does_not_fit_in_an_input_line() {
        assert_eq!(input_line(&[quoted("a\nb")]), None);
        assert_eq!(
            input_line(&["list".into(), quoted("a b")]).as_deref(),
            Some("list \"a b\"")
        );
    }
}
