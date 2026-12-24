// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde::{Deserialize, Serialize};

use super::{
    Answer, QueryError, ReadCommand, ReadReply,
    component::Component,
    output::Output,
    read,
    words::{Argument, fits_command_option, input_line, quoted, shell_command},
};

const ALL_PROPERTIES: &str = "all-properties";
const RECURSIVE: &str = "recursive";
const RAW: &str = "raw";
const FIELD_FORMAT: &str = "field-fmt";

/// The folder in which a session starts.
const COMMON: &str = "/Common";

/// The option of `list` and `show` that writes a file on the device.
#[doc(hidden)]
pub const SAVE_TO_FILE: &str = "save-to-file";

#[doc(hidden)]
#[must_use]
pub fn writes_a_file(word: &str) -> bool {
    word == SAVE_TO_FILE
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    List,
    Show,
    Help,
}

/// A read of one tmsh component: its configuration, its state or its manual
/// page.
///
/// Without a name, `list` and `show` read the objects in all folders. Some
/// components accept only one folder in a command. For these, the driver sends
/// one command for each level of folders, so a change between two commands is
/// possible.
///
/// ```
/// use bigip_driver_tmsh::query::Query;
///
/// let pools = Query::list("ltm pool".parse()?);
/// let members = Query::show("ltm pool".parse()?).named("/Common/web").argument("members");
/// # Ok::<(), bigip_driver_tmsh::query::ComponentError>(())
/// ```
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    action: Action,
    component: Component,
    #[serde(default = "root")]
    folder: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    pattern: Option<String>,
    #[serde(default)]
    arguments: Vec<Argument>,
    #[serde(default)]
    without_defaults: bool,
    /// The component is known to refuse `recursive`.
    #[serde(skip)]
    by_level: bool,
}

fn root() -> String {
    "/".into()
}

impl Query {
    fn new(action: Action, component: Component) -> Self {
        Self {
            action,
            component,
            folder: root(),
            name: None,
            pattern: None,
            arguments: Vec::new(),
            without_defaults: false,
            by_level: false,
        }
    }

    /// Reads configuration. Without arguments, the output has all properties,
    /// also those with a default value.
    #[must_use]
    pub fn list(component: Component) -> Self {
        Self::new(Action::List, component)
    }

    /// Reads the state or the statistics, with exact numbers.
    #[must_use]
    pub fn show(component: Component) -> Self {
        Self::new(Action::Show, component)
    }

    /// Reads the manual page of a component on the device.
    #[must_use]
    pub fn help(component: Component) -> Self {
        Self::new(Action::Help, component)
    }

    /// Reads only the object with this full path or name.
    ///
    /// tmsh finds more than one object if the name has `*`, `?`, `[` or `]`, so
    /// the driver refuses such a name. Use [`matching`](Self::matching) for it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self.pattern = None;
        self
    }

    /// Reads the objects with a name that agrees with this pattern, for example
    /// `/Common/web*`. A `*` does not agree with a `/`. After a `@`, the full
    /// path is a regular expression, for example `@/Common/web[0-9]+`.
    ///
    /// tmsh reports a failure if it finds no object.
    #[must_use]
    pub fn matching(mut self, pattern: impl Into<String>) -> Self {
        self.pattern = Some(pattern.into());
        self.name = None;
        self
    }

    /// Reads only the objects in this folder and in the folders below it, for
    /// example `/Common`. It has no effect on a query with a name.
    ///
    /// Use it only for a component with objects in folders.
    #[must_use]
    pub fn in_folder(mut self, folder: impl Into<String>) -> Self {
        self.folder = folder.into();
        self
    }

    /// Leaves out a setting of a `list` that has its default value, as a saved
    /// configuration does. Use it for the source of an iRule.
    #[must_use]
    pub fn without_defaults(mut self) -> Self {
        self.without_defaults = true;
        self
    }

    /// Reads each level of folders with its own command, for a component that
    /// refused `recursive`.
    pub(crate) fn by_level(mut self) -> Self {
        self.by_level = true;
        self
    }

    /// Adds an argument, for example a property or `view-by`.
    ///
    /// A `list` with arguments shows only what they select. The driver refuses
    /// `save-to-file`, because that option writes a file on the device.
    #[must_use]
    pub fn argument(mut self, argument: impl Into<Argument>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    /// Returns the options that make the output complete and exact. Not every
    /// component accepts them.
    fn options(&self) -> Vec<&'static str> {
        let mut options = match self.action {
            Action::List if self.arguments.is_empty() && !self.without_defaults => {
                vec![ALL_PROPERTIES]
            }
            Action::List | Action::Help => Vec::new(),
            Action::Show => vec![RAW, FIELD_FORMAT],
        };
        if self.reads_folders() && !self.by_level {
            options.push(RECURSIVE);
        }
        options.retain(|option| {
            !self
                .arguments
                .iter()
                .any(|a| a.any(&|word| word == *option))
        });
        options
    }

    fn reads_folders(&self) -> bool {
        self.name.is_none() && self.pattern.is_none() && self.action != Action::Help
    }

    /// Returns the words of the command. `level` selects the objects at one
    /// level below the folder.
    #[doc(hidden)]
    pub fn words(
        &self,
        options: &[&'static str],
        level: Option<String>,
    ) -> Result<Vec<String>, QueryError> {
        if self
            .arguments
            .iter()
            .any(|argument| argument.any(&writes_a_file))
        {
            return Err(QueryError::invalid(
                "tmsh argument",
                "the option save-to-file writes a file on the device",
            ));
        }
        if self
            .arguments
            .iter()
            .any(|argument| argument.token().is_some())
        {
            return Err(QueryError::invalid(
                "tmsh argument",
                "a read cannot have a secret",
            ));
        }
        let mut words = vec![
            match self.action {
                Action::List => "list",
                Action::Show => "show",
                Action::Help => "help",
            }
            .to_owned(),
        ];
        words.extend(self.component.words());
        if let Some(name) = &self.name {
            write_name(name, &mut words)?;
        }
        match &self.pattern {
            Some(_) if self.name.is_some() => {
                return Err(QueryError::invalid(
                    "object name",
                    "a query has a name or a pattern, not the two",
                ));
            }
            Some(pattern) => write_pattern(pattern, &mut words)?,
            None => words.extend(level),
        }
        // After a property, tmsh does not accept an option.
        words.extend(options.iter().map(|option| (*option).to_owned()));
        for argument in &self.arguments {
            argument.write(&mut words);
        }
        Ok(words)
    }

    fn request(
        &self,
        options: &[&'static str],
        level: Option<String>,
    ) -> Result<ReadCommand, QueryError> {
        let words = self.words(options, level)?;
        let Some(line) = input_line(&words).filter(|line| !line.contains('\0')) else {
            return Err(QueryError::invalid(
                "tmsh argument",
                "a read cannot have a line break or a NUL character",
            ));
        };
        if !self.reads_folders() {
            return Ok(ReadCommand {
                command: shell_command(&words),
                input: line + "\n",
            });
        }
        in_folder(&self.folder, &words, &line)
    }

    /// Runs the query, and leaves out each option that the component refuses.
    ///
    /// Some components refuse an unknown option. Others look for an object with
    /// the name of the option, and a few of these report success. If the message
    /// does not tell which option is wrong, the last try has none.
    ///
    /// # Errors
    /// The query could not be prepared, the carrier failed, or tmsh refused it.
    pub fn read<E: From<QueryError>>(
        &self,
        carrier: impl Fn(&ReadCommand) -> Result<ReadReply, E>,
    ) -> Result<Output, E> {
        self.read_with_folder(carrier).map(|(output, _)| output)
    }

    /// As [`Self::read`], with the folder that a short name in the text is
    /// relative to.
    pub(crate) fn read_with_folder<E: From<QueryError>>(
        &self,
        carrier: impl Fn(&ReadCommand) -> Result<ReadReply, E>,
    ) -> Result<(Output, &str), E> {
        let mut folder = &*self.folder;
        let mut options = self.options();
        let is_recursive = self.by_level || options.contains(&RECURSIVE);
        let answer = loop {
            let answer = read(&carrier, &self.request(&options, None)?)?;
            let refused = match &answer {
                Ok(answer) => used_as_name(&answer.text, &options),
                Err(message) => match mentioned(message, &options) {
                    None if !options.is_empty() && self.can_refuse_options(message) => {
                        options.clear();
                        continue;
                    }
                    refused => refused,
                },
            };
            match refused {
                Some(refused) => options.retain(|option| *option != refused),
                None => break answer.map_err(QueryError::Refused)?,
            }
        };
        let mut output = self.output(answer, &options, &self.folder);
        if is_recursive && !options.contains(&RECURSIVE) {
            let deepest = levels(&carrier, &self.folder)?;
            let below = |level: usize| -> Result<Option<Answer>, E> {
                let pattern = "*/".repeat(level) + "*";
                match read(&carrier, &self.request(&options, Some(pattern))?)? {
                    Ok(answer) => Ok(Some(answer)),
                    Err(message) if has_no_match(&message) => Ok(None),
                    Err(message) => Err(QueryError::Refused(message).into()),
                }
            };
            // No object is below the deepest folder. If the component finds one
            // there, it ignores folders, and the first answer has all objects.
            let ignores_folders = deepest > 0
                && !output.text.trim().is_empty()
                && below(deepest + 1)?.is_some_and(|answer| !answer.text.trim().is_empty());
            if !ignores_folders {
                for level in 1..=deepest {
                    if let Some(answer) = below(level)? {
                        output.add(self.output(answer, &options, &self.folder));
                    }
                }
            }
            // A few tables are empty in the root folder.
            if output.text.trim().is_empty() && self.folder == "/" {
                folder = COMMON;
                let common = self.clone().in_folder(COMMON);
                let answer = read(&carrier, &common.request(&options, None)?)?
                    .map_err(QueryError::Refused)?;
                output.add(self.output(answer, &options, COMMON));
            }
        }
        Ok((output, folder))
    }

    /// Returns true for a read of objects, and false for a manual page.
    #[doc(hidden)]
    #[must_use]
    pub fn reads_objects(&self) -> bool {
        self.action != Action::Help
    }

    /// Returns true if an option can be the cause of the failure. A failure of
    /// the device or of one object has a different cause, and a read without the
    /// options can then give only a part of the configuration.
    fn can_refuse_options(&self, message: &str) -> bool {
        let is_about_object = self
            .name
            .as_ref()
            .or(self.pattern.as_ref())
            .is_some_and(|name| message.contains(name));
        !is_about_object
            && (!message.contains("Unexpected Error") || message.contains("does not exist"))
            && self.component != Component::root()
    }

    fn output(&self, mut answer: Answer, options: &[&'static str], folder: &str) -> Output {
        if self.action == Action::Help {
            answer.text = strip_ansi_escapes::strip_str(&answer.text);
        }
        let folder = match self.name.as_ref().or(self.pattern.as_ref()) {
            None => Some(folder),
            Some(name) if name.starts_with('/') || name.starts_with("@/") => Some(COMMON),
            Some(_) => None,
        };
        Output::new(answer, options, &self.component, folder)
    }
}

/// Returns a command that starts in the folder. Only `-c` can change the folder
/// of the session.
/// # Errors
/// The folder or arguments cannot be represented in the command form.
#[doc(hidden)]
pub fn in_folder(folder: &str, words: &[String], line: &str) -> Result<ReadCommand, QueryError> {
    if !folder.starts_with('/') || quoted(folder) != folder {
        return Err(QueryError::invalid(
            "folder",
            "it is not a full path, for example /Common",
        ));
    }
    if !fits_command_option(words) {
        return Err(QueryError::invalid(
            "tmsh argument",
            "a read of folders cannot have one of the characters ; # { } ' | \\ in a word",
        ));
    }
    Ok(ReadCommand {
        command: format!("tmsh -q -c 'cd {folder}; {line}'"),
        input: format!("cd {folder}\n{line}\n"),
    })
}

/// Returns the number of levels of folders below this folder.
fn levels<E: From<QueryError>>(
    carrier: &impl Fn(&ReadCommand) -> Result<ReadReply, E>,
    folder: &str,
) -> Result<usize, E> {
    const FOLDERS: &str = "sys folder";
    let line = format!("list {FOLDERS} {RECURSIVE} one-line");
    let answer = read(carrier, &in_folder(folder, &[], &line)?)?.map_err(QueryError::Refused)?;
    let levels = answer
        .text
        .lines()
        .filter_map(|line| line.strip_prefix(FOLDERS)?.split_whitespace().next())
        .filter(|name| !name.starts_with('/'))
        .map(|name| name.split('/').count());
    Ok(levels.max().unwrap_or(0))
}

/// Adds the name of one object.
#[doc(hidden)]
pub fn write_name(name: &str, words: &mut Vec<String>) -> Result<(), QueryError> {
    let reason = if name.is_empty() {
        "it is empty"
    } else if name.contains(['*', '?', '[', ']']) || name.starts_with('@') || name == "all" {
        "tmsh can find more than one object with it"
    } else {
        Argument::from(name).write(words);
        return Ok(());
    };
    Err(QueryError::invalid("object name", reason))
}

/// Adds a pattern that can find more than one object.
#[doc(hidden)]
pub fn write_pattern(pattern: &str, words: &mut Vec<String>) -> Result<(), QueryError> {
    if pattern.is_empty() {
        return Err(QueryError::invalid("object name", "the pattern is empty"));
    }
    Argument::from(pattern).write(words);
    Ok(())
}

/// Returns true if no object is at this level, or if the component has no names
/// that a pattern can select.
fn has_no_match(message: &str) -> bool {
    [
        "was not found",
        "unknown property",
        "unexpected argument",
        "wildcard",
    ]
    .iter()
    .any(|reason| message.contains(reason))
}

/// Whether tmsh took `recursive` for the name of an object, although it reported
/// success.
pub(crate) fn recursive_as_name(text: &str) -> bool {
    used_as_name(text, &[RECURSIVE]).is_some()
}

/// Whether the cause of a refusal can be an option of a complete `list`. A
/// component that the device does not have is an argument that is not an option.
pub(crate) fn refuses_an_option(message: &str) -> bool {
    mentioned(message, &[RECURSIVE, ALL_PROPERTIES]).is_some()
        || (is_about_command(message) && !message.contains("unexpected argument"))
}

/// Whether a refusal names `all-properties`. Some components take this word as the
/// name of an object, such as `sys application template`.
pub(crate) fn refuses_all_properties(message: &str) -> bool {
    mentioned(message, &[ALL_PROPERTIES]).is_some()
}

/// Whether a refusal is about the words of the command, not about the device or
/// the account.
pub(crate) fn is_about_command(message: &str) -> bool {
    has_no_match(message)
        || ["does not exist", "Syntax Error"]
            .iter()
            .any(|t| message.contains(t))
}

fn mentioned(message: &str, options: &[&'static str]) -> Option<&'static str> {
    message
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '-')
        .find_map(|word| options.iter().find(|option| **option == word).copied())
}

/// Finds an option at the end of the first line, where a name is, or at the end
/// of a line that reports a missing object. With a name in the query, such a line
/// comes after the output for this name.
fn used_as_name(text: &str, options: &[&'static str]) -> Option<&'static str> {
    let first = text.lines().find(|line| !line.trim().is_empty());
    let missing = text
        .lines()
        .filter(|line| line.starts_with("Couldn't find "));
    first.into_iter().chain(missing).find_map(|line| {
        let (_, name) = line.trim_end_matches([' ', '{', '}']).rsplit_once(' ')?;
        options.iter().find(|option| **option == name).copied()
    })
}
