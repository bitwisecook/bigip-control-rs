// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads of any tmsh component, and changes through tmsh.

use std::ffi::{c_char, c_void};

use bigip_control::{
    Delivery,
    driver::tmsh::change::{self as tmsh, ChangeError, Command, Mode, Verb},
    driver::tmsh::query::{Argument, Output, Query},
};

use bigip_control_protocol::adaptor::settings::timeout_from_seconds;

use bigip_control_protocol::{
    adaptor::{raw::RawChanges, session::Session as Reader},
    driver::tmsh::change_failure,
};

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, RawResult, argument},
    },
    ffi::{Bytes, Out, OwnedText, Result, array, reply, string, write_view},
    secrets::TokenInput,
    session::Session,
    writer::Writer,
};

/// One word, one brace or one token. The braces make the list flat, so a C
/// caller can write it as one array.
#[repr(C)]
pub struct ArgumentInput {
    kind: u32,
    word: *const c_char,
    token: *const TokenInput,
}

/// # Safety
/// The array must have `count` readable values. Each non-null string in them,
/// and in their tokens, must be a readable C string.
unsafe fn arguments(data: *const ArgumentInput, count: usize) -> Result<Vec<Argument>> {
    // Each block that is open has its own list. The first one has the result.
    let mut open = vec![Vec::new()];
    // SAFETY: the caller has the same obligation.
    for input in unsafe { array(data, count, "invalid tmsh argument array") }? {
        let argument = match input.kind {
            // SAFETY: the caller has the same obligation.
            1 => Argument::from(unsafe { string(input.word) }?),
            2 => {
                open.push(Vec::new());
                continue;
            }
            3 if open.len() > 1 => Argument::Block(open.pop().unwrap_or_default()),
            3 => return Err("a block of tmsh arguments has no start".into()),
            4 => {
                // SAFETY: the pointer is null or a readable token.
                let token = unsafe { input.token.as_ref() }.ok_or("missing secret token")?;
                // SAFETY: the caller has the same obligation.
                Argument::Secret(unsafe { token.token() }?)
            }
            _ => return Err("unknown kind of tmsh argument".into()),
        };
        if let Some(list) = open.last_mut() {
            list.push(argument);
        }
    }
    match open.pop() {
        Some(list) if open.is_empty() => Ok(list),
        _ => Err("a block of tmsh arguments has no end".into()),
    }
}

/// # Safety
/// A non-null input must be a C string that stays readable for `'a`.
unsafe fn optional<'a>(input: *const c_char) -> Result<Option<&'a str>> {
    if input.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller has the same obligation.
    unsafe { string(input) }.map(Some)
}

#[repr(C)]
pub struct QueryInput {
    action: u32,
    component: *const c_char,
    folder: *const c_char,
    name: *const c_char,
    pattern: *const c_char,
    arguments: *const ArgumentInput,
    argument_count: usize,
    without_defaults: bool,
}

impl QueryInput {
    /// # Safety
    /// The arguments must be a readable array, and each non-null string must be a
    /// readable C string.
    unsafe fn query(&self) -> Result<Query> {
        // SAFETY: the caller has the same obligation.
        let component = unsafe { string(self.component) }?.parse()?;
        let mut query = match self.action {
            1 => Query::list(component),
            2 => Query::show(component),
            3 => Query::help(component),
            _ => return Err("unknown action of a tmsh query".into()),
        };
        // SAFETY: the caller has the same obligation.
        if let Some(folder) = unsafe { optional(self.folder) }? {
            query = query.in_folder(folder);
        }
        // SAFETY: the caller has the same obligation.
        let (name, pattern) = unsafe { (optional(self.name)?, optional(self.pattern)?) };
        query = match (name, pattern) {
            (Some(_), Some(_)) => return Err(NAME_AND_PATTERN.into()),
            (Some(name), None) => query.named(name),
            (None, Some(pattern)) => query.matching(pattern),
            (None, None) => query,
        };
        if self.without_defaults {
            query = query.without_defaults();
        }
        // SAFETY: the caller has the same obligation.
        let arguments = unsafe { arguments(self.arguments, self.argument_count) }?;
        Ok(arguments.into_iter().fold(query, Query::argument))
    }
}

const NAME_AND_PATTERN: &str = "a tmsh request has a name or a pattern, not the two";

#[repr(C)]
pub struct CommandInput {
    verb: u32,
    component: *const c_char,
    name: *const c_char,
    pattern: *const c_char,
    arguments: *const ArgumentInput,
    argument_count: usize,
    query: *const QueryInput,
    file: *const c_char,
}

/// The code of each verb is its index here plus one.
const VERBS: [Verb; 18] = [
    Verb::Copy,
    Verb::Create,
    Verb::Delete,
    Verb::Generate,
    Verb::Install,
    Verb::Load,
    Verb::Modify,
    Verb::Move,
    Verb::Publish,
    Verb::ResetStats,
    Verb::Restart,
    Verb::Revoke,
    Verb::Run,
    Verb::Save,
    Verb::SendMail,
    Verb::Start,
    Verb::Stop,
    Verb::Uninstall,
];
const REBOOT: u32 = 19;
const SHUTDOWN: u32 = 20;
const SAVE_TO_FILE: u32 = 21;

impl CommandInput {
    /// # Safety
    /// The arguments must be a readable array, the query must be null or
    /// readable, and each non-null string must be a readable C string.
    unsafe fn command(&self) -> Result<Command> {
        // SAFETY: the pointer is null or a readable query.
        let query = unsafe { self.query.as_ref() };
        let mut command = match self.verb {
            REBOOT | SHUTDOWN | SAVE_TO_FILE if !self.component.is_null() => {
                return Err("this tmsh command has no component".into());
            }
            REBOOT => Command::reboot(),
            SHUTDOWN => Command::shutdown(),
            SAVE_TO_FILE => {
                let query = query.ok_or("missing query for save-to-file")?;
                // SAFETY: the caller has the same obligation.
                Command::to_file(unsafe { query.query() }?, unsafe { string(self.file) }?)
            }
            verb => {
                let verb = usize::try_from(verb)
                    .ok()
                    .and_then(|verb| VERBS.get(verb.checked_sub(1)?))
                    .ok_or("unknown tmsh verb")?;
                // SAFETY: the caller has the same obligation.
                Command::new(*verb, unsafe { string(self.component) }?.parse()?)
            }
        };
        if self.verb != SAVE_TO_FILE && (query.is_some() || !self.file.is_null()) {
            return Err("only save-to-file has a query and a file".into());
        }
        // SAFETY: the caller has the same obligation.
        let (name, pattern) = unsafe { (optional(self.name)?, optional(self.pattern)?) };
        command = match (name, pattern) {
            (Some(_), Some(_)) => return Err(NAME_AND_PATTERN.into()),
            (Some(name), None) => command.named(name),
            (None, Some(pattern)) => command.matching(pattern),
            (None, None) => command,
        };
        // SAFETY: the caller has the same obligation.
        let arguments = unsafe { arguments(self.arguments, self.argument_count) }?;
        Ok(arguments.into_iter().fold(command, Command::argument))
    }
}

/// The output, and the settings of each object, so that C can read them in
/// place.
pub struct OutputHandle {
    output: Output,
    settings: Vec<Vec<(String, String)>>,
}

impl From<Output> for OutputHandle {
    fn from(output: Output) -> Self {
        let settings = output
            .entries
            .iter()
            .flatten()
            .map(|entry| entry.settings().collect())
            .collect();
        Self { output, settings }
    }
}

/// # Safety
/// The query must be as `bigip/driver.h` describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_tmsh(
    session: Option<&Session>,
    query: Option<&QueryInput>,
    error: Out<'_, OwnedText>,
) -> Option<Box<OutputHandle>> {
    reply(error, "tmsh read failed", || {
        let session = session.ok_or("missing managed session")?;
        // SAFETY: the caller has the same obligation.
        let query = unsafe { query.ok_or("missing tmsh query")?.query() }?;
        Ok(session.reader.read_tmsh(&query)?.into())
    })
}

/// # Safety
/// The query must be as `bigip/driver.h` describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_writer_tmsh(
    writer: Option<&Writer>,
    query: Option<&QueryInput>,
    error: Out<'_, OwnedText>,
) -> Option<Box<OutputHandle>> {
    reply(error, "tmsh read failed", || {
        let writer = writer.ok_or("missing writer")?;
        // SAFETY: the caller has the same obligation.
        let query = unsafe { query.ok_or("missing tmsh query")?.query() }?;
        Ok(writer.read(&query)?.into())
    })
}

/// Reads any tmsh component through a tmsh driver.
///
/// # Safety
/// The query must be as `bigip/driver.h` describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_tmsh_read(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    query: Option<&QueryInput>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutputHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        let query = query.ok_or_else(|| argument("missing tmsh query"))?;
        // SAFETY: the caller has the same obligation.
        let query = unsafe { query.query() }.map_err(argument)?;
        Ok(move |session: &Reader| Ok(session.read_tmsh(&query)?.into()))
    })
}

/// Releases an output. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_free(_: Option<Box<OutputHandle>>) {}

#[repr(C)]
pub struct OutputView {
    text: Bytes,
    warning_count: usize,
    option_count: usize,
    entry_count: usize,
    has_entries: bool,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_info(
    output: Option<&OutputHandle>,
    view: Out<'_, OutputView>,
) -> bool {
    write_view(
        view,
        output.map(|OutputHandle { output, .. }| OutputView {
            text: output.text.as_bytes().into(),
            warning_count: output.warnings.len(),
            option_count: output.options.len(),
            entry_count: output.entries.as_ref().map_or(0, Vec::len),
            has_entries: output.entries.is_some(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_warning(
    output: Option<&OutputHandle>,
    index: usize,
    view: Out<'_, Bytes>,
) -> bool {
    let warning = output.and_then(|output| output.output.warnings.get(index));
    write_view(view, warning.map(|warning| warning.as_bytes().into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_option(
    output: Option<&OutputHandle>,
    index: usize,
    view: Out<'_, Bytes>,
) -> bool {
    let option = output.and_then(|output| output.output.options.get(index));
    write_view(view, option.map(|option| option.as_bytes().into()))
}

#[repr(C)]
pub struct EntryView {
    header: Bytes,
    name: Bytes,
    body: Bytes,
    setting_count: usize,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_entry(
    output: Option<&OutputHandle>,
    index: usize,
    view: Out<'_, EntryView>,
) -> bool {
    let entry = output.and_then(|handle| {
        let entry = handle.output.entries.as_ref()?.get(index)?;
        Some(EntryView {
            header: entry.header.as_bytes().into(),
            name: entry.name.as_deref().into(),
            body: entry.body.as_bytes().into(),
            setting_count: handle.settings.get(index)?.len(),
        })
    });
    write_view(view, entry)
}

#[repr(C)]
pub struct SettingView {
    name: Bytes,
    value: Bytes,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tmsh_output_setting(
    output: Option<&OutputHandle>,
    entry: usize,
    index: usize,
    view: Out<'_, SettingView>,
) -> bool {
    let setting = output.and_then(|output| output.settings.get(entry)?.get(index));
    write_view(
        view,
        setting.map(|(name, value)| SettingView {
            name: name.as_bytes().into(),
            value: value.as_bytes().into(),
        }),
    )
}

fn mode(code: u32) -> Result<Mode> {
    match code {
        1 => Ok(Mode::Validate),
        2 => Ok(Mode::Apply),
        _ => Err("unknown mode of a tmsh change".into()),
    }
}

/// Runs one change, and writes how far it came if it fails. An input that is not
/// correct was not sent.
fn change<T>(
    writer: Option<&Writer>,
    limit_seconds: f64,
    delivery: Out<'_, u32>,
    error: Out<'_, OwnedText>,
    run: impl FnOnce(&Writer, crate::writer::TmshWriter<'_>) -> Result<T>,
) -> Option<Box<T>> {
    let mut reached = Delivery::NotSent;
    let value = reply(error, "tmsh change failed", || {
        let device = writer.ok_or("missing writer")?;
        let mut writer = device.tmsh();
        if limit_seconds != 0.0 {
            writer = writer.within(timeout_from_seconds(limit_seconds)?);
        }
        run(device, writer).inspect_err(|error| {
            if let Some(error) = error.downcast_ref::<ChangeError>() {
                reached = error.delivery();
            }
        })
    });
    if let Some(delivery) = delivery {
        delivery.write(match reached {
            _ if value.is_some() => 0,
            Delivery::NotSent => 1,
            Delivery::MaybeDelivered => 2,
            Delivery::Answered => 3,
        });
    }
    value
}

/// # Safety
/// The command must be as `bigip/driver.h` describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tmsh_run(
    writer: Option<&Writer>,
    command: Option<&CommandInput>,
    limit_seconds: f64,
    delivery: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> Option<Box<OutputHandle>> {
    change(writer, limit_seconds, delivery, error, |_, writer| {
        // SAFETY: the caller has the same obligation.
        let command = unsafe { command.ok_or("missing tmsh command")?.command() }?;
        let text = writer.run(&command)?;
        Ok(OutputHandle {
            output: Output {
                text,
                warnings: Vec::new(),
                options: Vec::new(),
                entries: None,
            },
            settings: Vec::new(),
        })
    })
}

/// # Safety
/// The commands must be as `bigip/driver.h` describes them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tmsh_transaction(
    writer: Option<&Writer>,
    commands: *const CommandInput,
    count: usize,
    submit: u32,
    limit_seconds: f64,
    delivery: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> bool {
    change(writer, limit_seconds, delivery, error, |_, writer| {
        // SAFETY: the caller has the same obligation.
        let commands = unsafe { array(commands, count, "invalid tmsh command array") }?
            .iter()
            // SAFETY: the caller has the same obligation.
            .map(|command| unsafe { command.command() })
            .collect::<Result<Vec<_>>>()?;
        Ok(writer.transaction(&commands, mode(submit)?)?)
    })
    .is_some()
}

/// # Safety
/// The configuration must be a readable buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tmsh_merge(
    writer: Option<&Writer>,
    configuration: Bytes,
    submit: u32,
    limit_seconds: f64,
    delivery: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> bool {
    change(writer, limit_seconds, delivery, error, |_, writer| {
        // SAFETY: the caller has the same obligation.
        let configuration = std::str::from_utf8(unsafe { configuration.readable() }?)?;
        Ok(writer.merge(configuration, mode(submit)?)?)
    })
    .is_some()
}

/// Runs one change with the writer of a tmsh driver. The writer has the resolver of the
/// providers.
fn send<T: Send + 'static, R>(
    on: On<'_>,
    limit_seconds: f64,
    out: Out<'_, Option<Box<T>>>,
    error: ErrorOut<'_>,
    prepare: impl FnOnce() -> RawResult<R>,
) -> u32
where
    R: FnOnce(&tmsh::Writer<RawChanges>) -> std::result::Result<T, ChangeError> + Send + 'static,
{
    let secrets = on.providers.and_then(|p| p.resolver().cloned());
    on.change(out, error, || {
        let limit = (limit_seconds != 0.0)
            .then(|| timeout_from_seconds(limit_seconds))
            .transpose()
            .map_err(argument)?;
        let run = prepare()?;
        Ok(move |transport| {
            let mut writer = tmsh::Writer::new(transport);
            if let Some(secrets) = secrets {
                writer = writer.with_secrets(secrets);
            }
            if let Some(limit) = limit {
                writer = writer.within(limit);
            }
            run(&writer).map_err(|error| change_failure(&error).into())
        })
    })
}

/// Runs one tmsh command one time through a tmsh driver.
///
/// # Safety
/// The command must be as `bigip/driver.h` describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_tmsh_run(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    command: Option<&CommandInput>,
    limit_seconds: f64,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutputHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    send(on, limit_seconds, out, error, || {
        let command = command.ok_or_else(|| argument("missing tmsh command"))?;
        // SAFETY: the caller has the same obligation.
        let command = unsafe { command.command() }.map_err(argument)?;
        Ok(move |writer: &tmsh::Writer<RawChanges>| {
            Ok(OutputHandle::from(Output {
                text: writer.run(&command)?,
                warnings: Vec::new(),
                options: Vec::new(),
                entries: None,
            }))
        })
    })
}

/// Runs commands in one tmsh transaction through a tmsh driver.
///
/// # Safety
/// The commands must be as `bigip/driver.h` describes them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_tmsh_transaction(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    commands: *const CommandInput,
    count: usize,
    submit: u32,
    limit_seconds: f64,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    send(on, limit_seconds, None, error, || {
        let mode = mode(submit).map_err(argument)?;
        // SAFETY: the caller has the same obligation.
        let commands = unsafe { array(commands, count, "invalid tmsh command array") }
            .map_err(argument)?
            .iter()
            // SAFETY: the caller has the same obligation.
            .map(|command| unsafe { command.command() }.map_err(argument))
            .collect::<RawResult<Vec<_>>>()?;
        Ok(move |writer: &tmsh::Writer<RawChanges>| writer.transaction(&commands, mode))
    })
}

/// Merges configuration text through a tmsh driver.
///
/// # Safety
/// The configuration must be a readable buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_tmsh_merge(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    configuration: Bytes,
    submit: u32,
    limit_seconds: f64,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    send(on, limit_seconds, None, error, || {
        let mode = mode(submit).map_err(argument)?;
        // SAFETY: the caller has the same obligation.
        let text = unsafe { configuration.readable() }.map_err(argument)?;
        let text = std::str::from_utf8(text).map_err(argument)?.to_owned();
        Ok(move |writer: &tmsh::Writer<RawChanges>| writer.merge(&text, mode))
    })
}

/// The place for the text that an edit function gives.
#[derive(Default)]
pub struct NewText(Option<Vec<u8>>);

/// # Safety
/// Non-null data must be readable for the length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tmsh_new_text_set(
    text: Option<&mut NewText>,
    data: *const c_void,
    length: usize,
) -> bool {
    // SAFETY: the caller has the same obligation.
    let data = unsafe { array(data.cast::<u8>(), length, "invalid text") };
    let (Some(text), Ok(data)) = (text, data) else {
        return false;
    };
    text.0 = Some(data.to_vec());
    true
}

type EditFunction = unsafe extern "C" fn(*mut c_void, Bytes, &mut NewText) -> bool;

/// Does the same as `Writer::edit`, with a function that can fail.
///
/// # Safety
/// The strings must be readable C strings. The function must obey `bigip/driver.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tmsh_edit(
    writer: Option<&Writer>,
    component: *const c_char,
    name: *const c_char,
    submit: u32,
    function: Option<EditFunction>,
    context: *mut c_void,
    limit_seconds: f64,
    changed: Out<'_, bool>,
    delivery: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> bool {
    let result = change(writer, limit_seconds, delivery, error, |device, writer| {
        let function = function.ok_or("missing edit function")?;
        let mode = mode(submit)?;
        // SAFETY: the caller has the same obligation.
        let (component, name) = unsafe { (string(component)?, string(name)?) };
        let query = Query::list(component.parse()?)
            .named(name)
            .without_defaults();
        let current = device.read(&query)?.text;
        let mut answer = NewText::default();
        // SAFETY: the caller gave this function and its context for this call.
        if !unsafe { function(context, current.as_bytes().into(), &mut answer) } {
            return Err("the edit function refused the change".into());
        }
        let Some(text) = answer.0.filter(|text| text != current.as_bytes()) else {
            return Ok(false);
        };
        writer.merge(std::str::from_utf8(&text)?, mode)?;
        Ok(true)
    });
    if let Some(changed) = changed {
        changed.write(result.as_deref().copied().unwrap_or_default());
    }
    result.is_some()
}
