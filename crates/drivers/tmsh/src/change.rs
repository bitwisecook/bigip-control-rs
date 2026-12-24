// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{borrow::Cow, fmt, sync::Arc, time::Duration};

use crate::query::{
    Argument, Component, Query, QueryError,
    write::{
        SAVE_TO_FILE, in_folder, input_line, login_command, quoted, shell_command, write_name,
        write_pattern,
    },
};
use base64::Engine as _;
use bigip_call::{Class, Delivery, Problem, secret};
use bigip_conf_tree::objects::{is_quotable, keeps_backslashes, quote_field};
use bigip_conf_tree::tmsh::{settings, stanzas, words};
use bigip_secrets::{SecretError, SecretResolver, resolve};
use serde::{Deserialize, Serialize};

fn validation_problem(message: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.tmsh.error",
        message.escape_debug().to_string(),
    )
}

fn invalid(subject: &str, reason: impl fmt::Display) -> Problem {
    validation_problem(&format!("invalid {subject}: {reason}"))
}

fn query_problem(error: &QueryError) -> Problem {
    validation_problem(&error.to_string())
}

fn secret_problem(error: &SecretError) -> Problem {
    secret::problem(error.reason(), error.to_string().escape_debug().to_string())
}

const LIMIT: Duration = Duration::from_secs(30);

/// The longest argument of a process on the device is 128 KiB.
const MAX_SCRIPT: usize = 120 * 1024;

/// Returns a shell command that has its standard input in itself.
fn with_input(command: &str, input: &str) -> String {
    let input = base64::engine::general_purpose::STANDARD.encode(input);
    format!("{{ printf %s '{input}' | base64 -d | {command}; }}")
}

/// Runs the commands in the standard input.
///
/// tmsh gives the status 0 for its input, also after a failure. But then it
/// writes an error.
const FROM_INPUT: &str = concat!(
    r"({ e=$(tmsh -q 2>&1 >&3 | grep -v '^\[api-status-warning] '); } 3>&1; ",
    r#"printf %s "$e" >&2; [ -z "$e" ])"#
);

/// Returns the input for tmsh that runs the script in a shell, if the script
/// fits. tmsh gives no status here, so a failure needs a message.
fn in_bash(script: &str) -> Option<String> {
    let script = format!("{script} || echo 'the command failed' >&2");
    let words = ["run", "util", "bash", "-c", &script].map(quoted);
    (script.len() <= MAX_SCRIPT).then(|| words.join(" ") + "\n")
}

/// A tmsh verb that can change the device.
///
/// [`Writer::transaction`] does `submit`, and [`Command::reboot`] and
/// [`Command::shutdown`] stop the device.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verb {
    #[serde(rename = "cp")]
    Copy,
    Create,
    Delete,
    Generate,
    Install,
    Load,
    Modify,
    #[serde(rename = "mv")]
    Move,
    Publish,
    ResetStats,
    Restart,
    Revoke,
    Run,
    Save,
    SendMail,
    Start,
    Stop,
    Uninstall,
}

impl Verb {
    /// Returns the word that tmsh uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "cp",
            Self::Create => "create",
            Self::Delete => "delete",
            Self::Generate => "generate",
            Self::Install => "install",
            Self::Load => "load",
            Self::Modify => "modify",
            Self::Move => "mv",
            Self::Publish => "publish",
            Self::ResetStats => "reset-stats",
            Self::Restart => "restart",
            Self::Revoke => "revoke",
            Self::Run => "run",
            Self::Save => "save",
            Self::SendMail => "send-mail",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Uninstall => "uninstall",
        }
    }
}

/// The options that make tmsh open an editor or ask for a password.
const INTERACTIVE: [&str; 2] = ["from-editor", "prompt-for-password"];

/// The components with a source, such as an iRule.
const WITH_SOURCE: [&str; 6] = [
    "cli script",
    "gtm rule",
    "ltm rule",
    "pem irule",
    "sys application apl-script",
    "sys application template",
];

#[derive(Clone, Eq, PartialEq)]
enum Action {
    On(Verb, Component),
    Reboot,
    Shutdown,
    ToFile(Box<Query>, String),
}

/// A tmsh command that can change the device. Only a [`Writer`] can run it.
///
/// The driver does not check that the component accepts the verb, the name or
/// the arguments. The device does.
///
/// The process list of the device shows the arguments of a process. Thus a
/// command with a value after an option such as `password` or `passphrase` goes
/// to tmsh as input, and only over SSH. Over REST, the driver refuses it. The
/// audit log of the device can have a command. Use a [token](Argument::Secret)
/// for such a value if the [`Writer`] has a resolver.
///
/// ```
/// use bigip_driver_tmsh::change::{Command, Verb};
/// use bigip_driver_tmsh::query::Argument;
///
/// let command = Command::new(Verb::Modify, "ltm pool".parse()?)
///     .named("/Common/web")
///     .argument("members")
///     .argument("add")
///     .argument(Argument::block(["192.0.2.1:80"]));
/// assert_eq!(command.to_string(), "modify ltm pool /Common/web");
/// # Ok::<(), bigip_driver_tmsh::query::ComponentError>(())
/// ```
#[derive(Clone, Eq, PartialEq)]
pub struct Command {
    action: Action,
    name: Option<String>,
    pattern: Option<String>,
    arguments: Vec<Argument>,
}

impl Command {
    fn with(action: Action) -> Self {
        Self {
            action,
            name: None,
            pattern: None,
            arguments: Vec::new(),
        }
    }

    #[must_use]
    pub fn new(verb: Verb, component: Component) -> Self {
        Self::with(Action::On(verb, component))
    }

    /// Restarts the device. An argument can select a slot or a boot volume.
    #[must_use]
    pub fn reboot() -> Self {
        Self::with(Action::Reboot)
    }

    /// Stops the device. An argument can select a slot.
    #[must_use]
    pub fn shutdown() -> Self {
        Self::with(Action::Shutdown)
    }

    /// Writes the output of a `show` to a new file in `/shared` on the device.
    /// `file` is only its name. Only some components accept this, for example
    /// `sys connection`.
    #[must_use]
    pub fn to_file(query: Query, file: impl Into<String>) -> Self {
        Self::with(Action::ToFile(Box::new(query), file.into()))
    }

    /// Sets the name of the object, after the component.
    ///
    /// The driver refuses a name that tmsh can use for more than one object:
    /// `all`, or a name with `*`, `?`, `[` or `]`. Use
    /// [`matching`](Self::matching) for it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self.pattern = None;
        self
    }

    /// Changes **each** object of one folder with a name that agrees with this
    /// pattern, for example `/Common/web*`. Read the objects with
    /// [`Query::matching`] first.
    ///
    /// tmsh reports success also if it finds no object, so read the objects
    /// again after the command. Not every verb accepts a pattern: tmsh refuses
    /// one after `modify`. A transaction cannot have a pattern.
    #[must_use]
    pub fn matching(mut self, pattern: impl Into<String>) -> Self {
        self.pattern = Some(pattern.into());
        self.name = None;
        self
    }

    /// Adds an argument after the name.
    #[must_use]
    pub fn argument(mut self, argument: impl Into<Argument>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    fn words(&self) -> Result<Vec<String>, Problem> {
        if let Some(token) = self.arguments.iter().find_map(Argument::token) {
            let (kind, token) = (None, token.clone());
            return Err(secret_problem(&SecretError::NoResolver { kind, token }));
        }
        let mut words = match &self.action {
            Action::On(verb, component) => std::iter::once(verb.as_str().to_owned())
                .chain(component.words())
                .collect(),
            Action::Reboot => vec!["reboot".to_owned()],
            Action::Shutdown => vec!["shutdown".to_owned()],
            Action::ToFile(query, _) if !query.reads_objects() => {
                return Err(invalid(
                    "tmsh command",
                    "tmsh cannot write a manual page to a file",
                ));
            }
            Action::ToFile(query, file) if !file.is_empty() && !file.contains('/') => {
                let mut words = query
                    .words(&[], None)
                    .map_err(|error| query_problem(&error))?;
                words.push(SAVE_TO_FILE.into());
                words.push(quoted(file));
                words
            }
            Action::ToFile(..) => {
                return Err(invalid("file", "it is not the name of a file in /shared"));
            }
        };
        if matches!(&self.action, Action::On(_, component) if component.is_root()) {
            return Err(invalid("tmsh command", "a change must have a component"));
        }
        if let Some(name) = &self.name {
            write_name(name, &mut words).map_err(|error| query_problem(&error))?;
        }
        if let Some(pattern) = &self.pattern {
            let (_, pattern) = split_pattern(pattern)?;
            write_pattern(pattern, &mut words).map_err(|error| query_problem(&error))?;
        }
        let kind = match &self.action {
            Action::On(_, component) => component.words().collect::<Vec<_>>().join(" "),
            _ => String::new(),
        };
        let mut before = "";
        for argument in &self.arguments {
            match argument {
                Argument::Word(text) if keeps_backslashes(&kind, before) => {
                    if !is_quotable(text) {
                        return Err(invalid(
                            "tmsh argument",
                            format!(
                                "{before} keeps its backslashes, so it needs one before each double quote, and an even number at the end"
                            ),
                        ));
                    }
                    words.push(quote_field(&kind, before, text).into_owned());
                }
                argument => argument.write(&mut words),
            }
            before = match argument {
                Argument::Word(word) => word,
                _ => "",
            };
        }
        let waits = |word: &str| INTERACTIVE.contains(&word);
        if self.arguments.iter().any(|argument| argument.any(&waits)) {
            return Err(invalid(
                "tmsh argument",
                "with from-editor or prompt-for-password, tmsh waits for a person",
            ));
        }
        if words.iter().any(|word| word.contains('\0')) {
            return Err(invalid("tmsh argument", "it has a NUL character"));
        }
        Ok(words)
    }

    fn secrets(&self) -> Vec<&str> {
        let mut secrets = Vec::new();
        find_secrets(&self.arguments, &mut secrets);
        secrets
    }

    /// Returns true if tmsh opens an editor when it reads this command from its
    /// input, because the component has a source and the command gives none.
    fn opens_an_editor(&self) -> bool {
        matches!(
            &self.action,
            Action::On(Verb::Create | Verb::Modify, component)
                if WITH_SOURCE.contains(&component.as_str())
        ) && self.arguments.is_empty()
    }

    /// Returns true for a command that a transaction delays until the end.
    /// On 21.1.0.4 a `publish` of an LTM policy draft that exists before the
    /// transaction commits with it, and does not run when the transaction
    /// fails. Other verbs, and a publish of another component, are not proved,
    /// so they stay out.
    /// True if this creates an LTM policy that another command of the same
    /// transaction publishes.
    fn creates_a_draft_in<'a>(&self, mut commands: impl Iterator<Item = &'a Self>) -> bool {
        let is = |command: &Self, verb: Verb| {
            matches!(&command.action, Action::On(found, component)
                if *found == verb && component.as_str() == "ltm policy")
        };
        is(self, Verb::Create)
            && self.name.is_some()
            && commands.any(|other| is(other, Verb::Publish) && other.name == self.name)
    }

    fn fits_transaction(&self) -> bool {
        let fits = match &self.action {
            Action::On(Verb::Create | Verb::Modify | Verb::Delete, _) => true,
            Action::On(Verb::Publish, component) => component.as_str() == "ltm policy",
            _ => false,
        };
        fits && self.pattern.is_none()
    }
}

/// Divides a pattern into its folder and the pattern of the name. A component
/// without folders has no folder in the pattern.
fn split_pattern(pattern: &str) -> Result<(Option<&str>, &str), Problem> {
    let Some((folder, name)) = pattern.rsplit_once('/') else {
        return Ok((None, pattern));
    };
    if !folder.starts_with('/') || folder.contains(['*', '?', '[', ']']) {
        return Err(invalid(
            "object name",
            "a pattern of a change must start with one full folder, for example /Common/web*",
        ));
    }
    Ok((Some(folder), name))
}

/// Returns the arguments with the value of each secret in place of its token.
fn with_values(
    resolver: &dyn SecretResolver,
    arguments: &[Argument],
) -> Result<Vec<Argument>, Problem> {
    let mut filled = Vec::with_capacity(arguments.len());
    for argument in arguments {
        filled.push(match argument {
            Argument::Word(_) => argument.clone(),
            Argument::Block(arguments) => Argument::Block(with_values(resolver, arguments)?),
            Argument::Secret(token) => {
                // Only then do the driver and the device hide the value.
                if !matches!(filled.last(), Some(Argument::Word(option)) if secret::is_secret_field(option))
                {
                    return Err(invalid(
                        "tmsh command",
                        format!("{token} is not after an option for a secret"),
                    ));
                }
                let value = resolve(resolver, token).and_then(|value| match value.reveal_text() {
                    // tmsh reads this word as no value.
                    Ok("none") | Err(_) => Err(SecretError::Value(token.clone())),
                    Ok(text) => Ok(text.to_owned()),
                });
                Argument::Word(value.map_err(|error| secret_problem(&error))?)
            }
        });
    }
    Ok(filled)
}

/// Finds each value after an option that has a secret.
fn find_secrets<'a>(arguments: &'a [Argument], secrets: &mut Vec<&'a str>) {
    for pair in arguments.windows(2) {
        if let [Argument::Word(option), Argument::Word(value)] = pair
            && secret::is_secret_field(option)
            && !matches!(value.as_str(), "" | "none")
        {
            secrets.push(value);
        }
    }
    for argument in arguments {
        if let Argument::Block(arguments) = argument {
            find_secrets(arguments, secrets);
        }
    }
}

/// Shows the command without its arguments, because one can be private.
impl fmt::Display for Command {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.action {
            Action::On(verb, component) => write!(formatter, "{} {component}", verb.as_str())?,
            Action::Reboot => formatter.write_str("reboot")?,
            Action::Shutdown => formatter.write_str("shutdown")?,
            Action::ToFile(_, file) => write!(formatter, "output to file {file}")?,
        }
        match self.name.as_ref().or(self.pattern.as_ref()) {
            Some(name) => write!(formatter, " {name}"),
            None => Ok(()),
        }
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Command({self}, ..)")
    }
}

/// What the device does with a transaction or a configuration.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The device finds the errors, and changes nothing.
    Validate,
    /// The device makes all the changes or none.
    Apply,
}

/// One change in the form that a transport sends.
pub struct Change {
    summary: String,
    command: String,
    input: Option<String>,
    tmsh_input: Option<String>,
    tmsh_command: Option<String>,
    has_secret: bool,
    limit: Duration,
}

impl Change {
    /// Returns the command for a shell. It gives a status that is not zero if
    /// tmsh reports a failure.
    #[must_use]
    pub fn shell_command(&self) -> &str {
        &self.command
    }

    /// Returns the standard input of [`shell_command`](Self::shell_command).
    #[must_use]
    pub fn input(&self) -> Option<&str> {
        self.input.as_deref()
    }

    /// Returns the same change as input for tmsh, for an account whose login
    /// shell is tmsh. It is `None` if tmsh cannot read the change from its
    /// input.
    ///
    /// There, tmsh gives exit status 0 also after a failure. It writes the
    /// failure to standard error. Use [`tmsh_command`](Self::tmsh_command) if
    /// the change has one.
    #[must_use]
    pub fn tmsh_input(&self) -> Option<&str> {
        self.tmsh_input.as_deref()
    }

    /// Returns the same change as one command for an account whose login shell
    /// is tmsh. The server gives it to tmsh, which gives exit status 1 if it
    /// fails.
    ///
    /// It is `None` for a transaction, which tmsh accepts only as input, and
    /// for a change with a secret, which goes only as input.
    #[must_use]
    pub fn tmsh_command(&self) -> Option<&str> {
        self.tmsh_command.as_deref()
    }

    /// Returns true if the input has a secret. A transport then sends the input
    /// only as standard input, and never as a part of a command.
    #[must_use]
    pub fn has_secret(&self) -> bool {
        self.has_secret
    }

    /// Returns the longest time for the change. A transport with a limit of its
    /// own can ignore this one.
    #[must_use]
    pub fn limit(&self) -> Duration {
        self.limit
    }

    /// Reports that the device did not get the change.
    #[must_use]
    pub fn not_sent(&self, reason: Problem) -> ChangeError {
        ChangeError::NotSent {
            change: self.summary.clone(),
            reason: Box::new(reason),
        }
    }

    /// Reports that tmsh, or the service in front of it, refused the change.
    #[must_use]
    pub fn refused(&self, message: impl Into<String>) -> ChangeError {
        ChangeError::Refused {
            change: self.summary.clone(),
            message: message.into(),
        }
    }

    /// Reports that the device possibly got the change.
    #[must_use]
    pub fn uncertain(&self, reason: Problem) -> ChangeError {
        ChangeError::Uncertain {
            change: self.summary.clone(),
            reason: Box::new(reason),
        }
    }
}

/// Shows the change without its values, because one can be private.
impl fmt::Display for Change {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.summary)
    }
}

impl fmt::Debug for Change {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Change({self}, ..)")
    }
}

/// A change that the device did not confirm.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ChangeError {
    /// The device did not get the change.
    #[error("not sent: {change}")]
    NotSent {
        change: String,
        #[source]
        reason: Box<Problem>,
    },
    /// The device reported a failure.
    ///
    /// A `create`, `modify` or `delete`, a transaction and a merge then change
    /// nothing. Another verb, such as `run` or `install`, can do a part of its
    /// work before it fails.
    #[error("the device refused {change}: {message}")]
    Refused { change: String, message: String },
    /// Read the objects before you send another change.
    #[error("the result is not known: {change}")]
    Uncertain {
        change: String,
        #[source]
        reason: Box<Problem>,
    },
}

impl ChangeError {
    /// Returns how far the change came.
    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::NotSent { .. } => Delivery::NotSent,
            Self::Refused { .. } => Delivery::Answered,
            Self::Uncertain { .. } => Delivery::MaybeDelivered,
        }
    }
}

/// A connection that can change a device through tmsh.
pub trait ChangeTransport {
    /// Sends the change one time, and returns the output.
    ///
    /// # Errors
    /// Returns an error if the device did not confirm the change. The kind of
    /// error tells if the device got it.
    fn apply(&self, change: &Change) -> Result<String, ChangeError>;
}

impl<T: ChangeTransport + ?Sized> ChangeTransport for &T {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        (**self).apply(change)
    }
}

/// Changes a device through tmsh.
///
/// Bind the writer to a transport that permits writes.
///
/// The writer sends each change one time. It does not read the objects before
/// or after, and it does not save the configuration. To save it, run
/// `save sys config`.
pub struct Writer<T> {
    transport: T,
    limit: Duration,
    secrets: Option<Arc<dyn SecretResolver>>,
}

impl<T: fmt::Debug> fmt::Debug for Writer<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Writer")
            .field("transport", &self.transport)
            .field("limit", &self.limit)
            .field("has_secrets", &self.secrets.is_some())
            .finish()
    }
}

impl<T: ChangeTransport> Writer<T> {
    /// Binds the writer to a connection. A change can take 30 seconds.
    #[must_use]
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            limit: LIMIT,
            secrets: None,
        }
    }

    /// Gives the writer the resolver for the secrets in its commands.
    ///
    /// ```
    /// use bigip_driver_tmsh::change::{Command, Verb};
    /// use bigip_call::secret::SecretToken;
    ///
    /// let command = Command::new(Verb::Modify, "ltm monitor http".parse()?)
    ///     .named("/Common/probe")
    ///     .argument("password")
    ///     .argument(SecretToken::new("checkout-probe")?);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_secrets(mut self, resolver: impl SecretResolver + 'static) -> Self {
        self.secrets = Some(Arc::new(resolver));
        self
    }

    /// Gets the values for a command, if the writer has a resolver.
    fn filled<'a>(&self, command: &'a Command) -> Result<Cow<'a, Command>, Problem> {
        let mut command = Cow::Borrowed(command);
        if let Some(resolver) = self.secrets.as_deref()
            && command
                .arguments
                .iter()
                .any(|argument| argument.token().is_some())
        {
            let arguments = with_values(resolver, &command.arguments)?;
            command.to_mut().arguments = arguments;
        }
        Ok(command)
    }

    /// Sets the longest time for one change, for example for `install` or
    /// `save sys ucs`.
    #[must_use]
    pub fn within(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// Runs one command, and returns its output.
    ///
    /// # Errors
    /// Returns an error if the command is not valid or the device did not
    /// confirm it.
    pub fn run(&self, command: &Command) -> Result<String, ChangeError> {
        let command = self
            .filled(command)
            .map_err(|reason| ChangeError::NotSent {
                change: command.to_string(),
                reason: Box::new(reason),
            })?;
        let change = self.prepare(command.to_string(), || {
            let words = command.words()?;
            if let Some(pattern) = &command.pattern
                && command.secrets().is_empty()
                && let (Some(folder), _) = split_pattern(pattern)?
            {
                // With a full path, tmsh finds nothing and reports success. If
                // the folder does not exist, `-c` and the command of a tmsh
                // login shell do not run the second command, but the input of
                // tmsh does.
                let line = input_line(&words)
                    .ok_or_else(|| invalid("tmsh argument", "it has a line break"))?;
                let request =
                    in_folder(folder, &words, &line).map_err(|error| query_problem(&error))?;
                return Ok(Parts {
                    tmsh_input: in_bash(request.shell_command()),
                    tmsh_command: Some(request.tmsh_command()),
                    command: request.shell_command().into(),
                    input: None,
                    has_secret: false,
                });
            }
            let line = input_line(&words).map(|line| line + "\n");
            if !command.secrets().is_empty() {
                if command.pattern.is_some() {
                    return Err(invalid(
                        "tmsh command",
                        "a command with a secret cannot have a pattern",
                    ));
                }
                let line = line.ok_or_else(|| {
                    invalid("tmsh argument", "a command with a secret has a line break")
                })?;
                return Ok(Parts {
                    command: FROM_INPUT.into(),
                    input: Some(line.clone()),
                    tmsh_input: Some(line),
                    tmsh_command: None,
                    has_secret: true,
                });
            }
            let opens_an_editor = command.opens_an_editor();
            let command = shell_command(&words);
            Ok(Parts {
                // tmsh cannot read a line break from its input, but a shell can.
                tmsh_input: line
                    .filter(|_| !opens_an_editor)
                    .or_else(|| in_bash(&with_input("bash", &command))),
                command,
                input: None,
                tmsh_command: None,
                has_secret: false,
            })
        })?;
        self.send(&change, &command.secrets())
    }

    /// Sends a change, and reads the answer to an input. tmsh gives the status
    /// 0 for each input, and writes a failed `submit` to the output. After a
    /// line that it does not take, a `submit` commits the other lines, so this
    /// refusal is not certain.
    fn confirmed(&self, change: &Change) -> Result<String, ChangeError> {
        let input = change.input.as_deref();
        let reply = match self.transport.apply(change) {
            Ok(output) if input.is_some() && crate::failed(&output) => {
                Err(change.refused(output.trim()))
            }
            reply => reply,
        };
        match reply {
            Err(ChangeError::Refused { message, .. })
                if input.is_some_and(|input| input.ends_with(crate::SUBMIT))
                    && message.contains(crate::SYNTAX)
                    && !message.contains(crate::FAILED) =>
            {
                let reason = format!(
                    "tmsh did not take a line of the transaction, and it possibly committed the others: {message}"
                );
                Err(change.uncertain(
                    Problem::new(Class::Unavailable, "bigip.commit.unknown", reason)
                        .delivered(Delivery::MaybeDelivered),
                ))
            }
            reply => reply,
        }
    }

    /// Sends a change. A message of tmsh can repeat a part of the command, also
    /// in a form that is not the exact value, such as with other quotes or
    /// escapes. Thus a refusal of a command with a secret gives fixed text only,
    /// and the output loses each secret.
    fn send(&self, change: &Change, secrets: &[&str]) -> Result<String, ChangeError> {
        let without_secrets = |text: String| {
            secrets.iter().fold(text, |text, secret| {
                text.replace(&quoted(secret), "(secret)")
                    .replace(secret, "(secret)")
            })
        };
        match self.confirmed(change) {
            Ok(output) => Ok(without_secrets(output)),
            Err(ChangeError::Refused { change, .. }) if !secrets.is_empty() => {
                Err(ChangeError::Refused {
                    change,
                    message: "the device refused the change. Its text is not shown, \
                              because the command has a secret."
                        .into(),
                })
            }
            Err(ChangeError::Refused { change, message }) => Err(ChangeError::Refused {
                change,
                message: without_secrets(message),
            }),
            Err(ChangeError::Uncertain { change, .. }) if !secrets.is_empty() => {
                Err(ChangeError::Uncertain {
                    change,
                    reason: Box::new(
                        invalid(
                            "answer",
                            "its text is not shown, because the command has a secret",
                        )
                        .delivered(Delivery::MaybeDelivered),
                    ),
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Runs the commands in one transaction. tmsh goes on after a line that it
    /// does not take, and a `submit` then commits the others. Thus the writer
    /// first sends the commands without the `submit`, in a session that ends,
    /// and sends the transaction only if tmsh took each one. Only `create`, `modify` and
    /// `delete` of one object, and `publish` of an LTM policy, can be in it,
    /// because tmsh can run other commands immediately.
    ///
    /// The evidence is a lab test on 21.1.0.4, through REST and tmsh: a
    /// publish of a draft that exists joined a transaction with a fence, also
    /// when traffic used the published policy, and a refused transaction left
    /// the draft and the published policy as they were. A create and a publish
    /// of one draft in one transaction failed, so this refuses it. The publish
    /// of other kinds was not tested, so this refuses it too. Another build
    /// needs the same test.
    ///
    /// # Errors
    /// Returns an error if a command is not valid, or if the device did not
    /// confirm the transaction. If the device refused it, nothing changed.
    pub fn transaction(&self, commands: &[Command], mode: Mode) -> Result<(), ChangeError> {
        let summary = format!("transaction with {} commands", commands.len());
        let commands = commands
            .iter()
            .map(|command| self.filled(command))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|reason| ChangeError::NotSent {
                change: summary.clone(),
                reason: Box::new(reason),
            })?;
        let secrets: Vec<_> = commands
            .iter()
            .flat_map(|command| command.secrets())
            .collect();
        let lines = || {
            let mut input = String::from("create cli transaction\n");
            for command in &commands {
                if !command.fits_transaction() {
                    return Err(invalid(
                        "transaction",
                        format!(
                            "it can have only create, modify and delete of one object, and publish of an LTM policy: {command}"
                        ),
                    ));
                }
                if command.opens_an_editor() {
                    return Err(invalid(
                        "transaction",
                        format!("the command has no source, so use a merge: {command}"),
                    ));
                }
                let line = input_line(&command.words()?)
                    .ok_or_else(|| invalid("transaction", "a value has a line break"))?;
                input += &line;
                input.push('\n');
            }
            if let Some(command) = commands
                .iter()
                .find(|command| command.creates_a_draft_in(commands.iter().map(AsRef::as_ref)))
            {
                // On 21.1.0.4 the device refuses a create and a publish of one LTM
                // policy in one transaction.
                return Err(invalid(
                    "transaction",
                    format!(
                        "it cannot create and publish one LTM policy, so create it first: {command}"
                    ),
                ));
            }
            if commands.is_empty() {
                return Err(invalid("transaction", "it has no commands"));
            }
            Ok(input)
        };
        let prepare = |end: &str| {
            self.prepare(summary.clone(), || {
                let input = lines()? + end;
                Ok(Parts {
                    command: FROM_INPUT.into(),
                    input: Some(input.clone()),
                    tmsh_input: Some(input),
                    tmsh_command: None,
                    has_secret: !secrets.is_empty(),
                })
            })
        };
        if mode == Mode::Validate {
            let change = prepare("submit cli transaction validate-only\n")?;
            return self.send(&change, &secrets).map(drop);
        }
        let rehearsal = prepare("")?;
        let output = self
            .send(&rehearsal, &secrets)
            .map_err(|error| match error {
                ChangeError::Uncertain { reason, .. } => {
                    rehearsal.not_sent(reason.delivered(Delivery::NotSent))
                }
                error => error,
            })?;
        if output.matches(crate::TAKEN).count() != commands.len() {
            return Err(rehearsal.refused(output.trim()));
        }
        self.send(&prepare(crate::SUBMIT)?, &secrets).map(drop)
    }

    /// Merges configuration text, such as the stanzas of an SCF, into the
    /// running configuration. This is the way to send an iRule, because tmsh
    /// does not accept its source as an argument.
    ///
    /// The text goes as tmsh input after `load sys config merge
    /// from-terminal`, so it needs no file and no shell, and a partition
    /// manager can send it. It is only in the standard input, also when it
    /// has a secret. Over REST the input goes through `util/bash`, which only
    /// an administrator can use; REST refuses a text with a secret that the
    /// device has not encrypted, and an error does not show its values.
    /// Code, such as an iRule, and text that the parser cannot read can hold
    /// a secret that no field name shows, so they count as a secret.
    ///
    /// # Errors
    /// Returns an error if the text is empty, if a database variable in it has a
    /// value without escapes, as an SCF does, or if the device did not confirm
    /// the merge. If the device refused it, nothing changed.
    pub fn merge(&self, configuration: &str, mode: Mode) -> Result<(), ChangeError> {
        let found = text_secrets(configuration);
        let secrets: Vec<&str> = found.values.iter().map(String::as_str).collect();
        let change = self.prepare("merge of configuration".into(), || {
            if configuration.trim().is_empty() || configuration.contains('\0') {
                return Err(invalid(
                    "configuration",
                    "it is empty or has a NUL character",
                ));
            }
            crate::check_variables(configuration)?;
            let verify = match mode {
                Mode::Validate => " verify",
                Mode::Apply => "",
            };
            let mut input = format!("load sys config merge from-terminal{verify}\n");
            input.push_str(configuration);
            if !configuration.ends_with('\n') {
                input.push('\n');
            }
            Ok(Parts {
                command: FROM_INPUT.into(),
                input: Some(input.clone()),
                tmsh_input: Some(input),
                tmsh_command: None,
                has_secret: found.has_secret(),
            })
        })?;
        self.send(&change, &secrets).map(|_| ())
    }

    fn prepare(
        &self,
        summary: String,
        parts: impl FnOnce() -> Result<Parts, Problem>,
    ) -> Result<Change, ChangeError> {
        match parts() {
            Ok(Parts {
                command,
                input,
                tmsh_input,
                tmsh_command,
                has_secret,
            }) => Ok(Change {
                summary,
                command,
                // A transaction has more than one line.
                tmsh_command: tmsh_command.or_else(|| {
                    tmsh_input
                        .as_deref()
                        .filter(|input| !has_secret && input.trim_end().lines().count() == 1)
                        .map(login_command)
                }),
                input,
                tmsh_input,
                has_secret,
                limit: self.limit,
            }),
            Err(reason) => Err(ChangeError::NotSent {
                change: summary,
                reason: Box::new(reason),
            }),
        }
    }
}

/// The secrets in configuration text, as the parser of bigip-conf-tree reads
/// it.
#[derive(Default)]
struct TextSecrets {
    /// The values of secret fields that the device has not encrypted. A value
    /// of the device starts with `$M$`, and `none` is no value.
    values: Vec<String>,
    /// The text has code, such as an iRule, or text that the parser cannot
    /// read. Either can hold a secret that no field name shows.
    opaque: bool,
}

impl TextSecrets {
    fn has_secret(&self) -> bool {
        self.opaque || !self.values.is_empty()
    }
}

/// Kinds whose body is code or a script, not fields.
const CODE_KINDS: [&str; 8] = [
    "ltm rule",
    "gtm rule",
    "rule",
    "pem irule",
    "sys icall script",
    "cli script",
    "sys application template",
    "ltm message-routing",
];

fn text_secrets(configuration: &str) -> TextSecrets {
    let (blocks, complete) = stanzas(configuration);
    let mut found = TextSecrets {
        opaque: !complete,
        ..TextSecrets::default()
    };
    for block in &blocks {
        let header = block.header.trim_start();
        if CODE_KINDS.iter().any(|kind| {
            header
                .strip_prefix(kind)
                .is_some_and(|rest| rest.starts_with(' '))
        }) {
            found.opaque = true;
        }
        body_secrets(&block.body, &mut found.values);
    }
    found
}

/// Adds the secret values of one body, and of each block in it.
fn body_secrets(body: &str, values: &mut Vec<String>) {
    for property in settings(body) {
        let value = property.value.trim();
        if let Some(inner) = value
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            body_secrets(inner, values);
            continue;
        }
        // tmsh accepts more than one field on a line, such as
        // `{ username probe password "x y" }`.
        let words = words(&format!("{} {value}", property.key));
        for pair in words.windows(2) {
            let value = pair[1].as_str();
            if secret::is_secret_field(&pair[0])
                && !matches!(value, "" | "none" | "{" | "}")
                && !value.starts_with("$M$")
            {
                values.push(value.to_owned());
            }
        }
    }
}

struct Parts {
    command: String,
    input: Option<String>,
    tmsh_input: Option<String>,
    /// The command for a tmsh login shell, if it is not the one line of
    /// `tmsh_input`.
    tmsh_command: Option<String>,
    has_secret: bool,
}
