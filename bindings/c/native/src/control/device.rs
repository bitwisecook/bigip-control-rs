// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The device of an authority, and its loads.

use std::ffi::{CString, c_char};
use std::ptr;
use std::time::Duration;

use bigip_control::baseline::onboarding::{Extension, Task, TaskId, TaskState};
use bigip_control::blocking::{self};
use bigip_control::{Kind, Read};
use bigip_control_protocol::onboarding;

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::error::{ErrorOut, Outcome, borrowed, done, invalid, json_out, status, text};
use super::key::{KeyHandle, key_of};
use super::value::{text_in, texts_in};
use super::view::ViewHandle;
/// A device of the adaptor.
pub struct DeviceHandle {
    pub(super) device: blocking::Device,
    pub(super) authority: CString,
}

/// Frees a device. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_free(_: Option<Box<DeviceHandle>>) {}

/// The authority of a device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_authority(device: Option<&DeviceHandle>) -> *const c_char {
    borrowed(device.map(|d| &d.authority))
}

/// What a load reads, and the limit of its wait.
#[repr(C)]
pub struct LoadOptions {
    keys: *const Option<&'static KeyHandle>,
    key_count: usize,
    follow: *const *const c_char,
    follow_count: usize,
    whole: bool,
    pub(super) call: Option<&'static CallHandle>,
    kinds: *const *const c_char,
    kind_count: usize,
    partial: bool,
}

impl LoadOptions {
    /// The read of the options.
    ///
    /// # Safety
    /// Each text, key and array of the options is readable.
    pub(super) unsafe fn read(&self) -> Outcome<Read> {
        // SAFETY: the caller promises readable arrays and texts.
        let (keys, follow, kinds) = unsafe {
            (
                array(self.keys, self.key_count, "invalid keys")
                    .map_err(|e| invalid(e.to_string()))?,
                texts_in(self.follow, self.follow_count)?,
                texts_in(self.kinds, self.kind_count)?,
            )
        };
        let read = Read {
            names: keys
                .iter()
                .map(|k| {
                    k.map(|k| k.key.clone())
                        .ok_or_else(|| invalid("missing key"))
                })
                .collect::<Outcome<_>>()?,
            kinds: kinds.iter().map(|kind| Kind::new(kind)).collect(),
            follow,
            whole: self.whole,
            partial: self.partial,
        };
        if read.kinds.is_empty() && read.names.is_empty() {
            return Err(invalid("give a kind or keys"));
        }
        Ok(read)
    }
}

/// Loads a fresh immutable view of the requested objects and links.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_load(
    device: Option<&DeviceHandle>,
    options: Option<&LoadOptions>,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises readable load options and their pointed-to data.
    unsafe { bigip_device_load_kept(device, options, 0, out, error) }
}

/// Loads an immutable view and permits cached answers younger than the given limit.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_load_kept(
    device: Option<&DeviceHandle>,
    options: Option<&LoadOptions>,
    max_age_ms: u64,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let options = options.ok_or_else(|| invalid("missing options"))?;
        // SAFETY: the caller promises readable options.
        let read = unsafe { options.read() }?;
        let device = device.device.clone();
        let max_age = Duration::from_millis(max_age_ms);
        let view = wait(
            options.call,
            || None,
            move |call| device.load_kept(call, read, max_age),
        )?;
        Ok(ViewHandle::new(&view))
    })
}

/// The version and the build of the device as JSON.
/// Free the result with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_identity(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let found = wait(call, || None, move |call| device.identity(call))?;
        Ok(serde_json::json!({"version": found.version, "build": found.build}))
    })
}

/// What the account of the device can see as JSON, or `null` for a device
/// without an account. Free the result with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_access(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let found = wait(call, || None, move |call| device.access(call))?;
        Ok(found.map_or(serde_json::Value::Null, |access| {
            let roles = access.roles.iter();
            let roles = roles.map(|(partition, role)| (partition.to_string(), role.to_string()));
            serde_json::json!({
                "account": access.account.name,
                "shell": access.shell.as_str(),
                "roles": roles.collect::<std::collections::BTreeMap<_, _>>(),
                "sees_all_partitions": access.sees_all_partitions(),
            })
        }))
    })
}

/// Probes the configured account with a supplied password token.
/// Free the JSON result with `bigip_text_free`.
/// # Safety
/// The fields of the supplied token are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_first_contact(
    device: Option<&DeviceHandle>,
    current: Option<&crate::secrets::TokenInput>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let token = current.ok_or_else(|| invalid("missing bootstrap credential token"))?;
        // SAFETY: the caller promises readable token fields.
        let token = unsafe { token.token() }.map_err(|error| invalid(error.to_string()))?;
        let state = wait(
            call,
            || None,
            move |call| device.first_contact(call, &token),
        )?;
        let (state, http_status) = state.parts();
        Ok(serde_json::json!({ "state": state, "http_status": http_status }))
    })
}

/// Reads local baseline readiness as JSON. Free the text with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_baseline_readiness(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let report = wait(call, || None, move |call| device.baseline_readiness(call))?;
        Ok(serde_json::json!({
            "mcp_phase": report.mcp_phase,
            "config": report.config,
            "license": report.license,
            "provision": report.provision,
            "configuration_ready": report.configuration_ready(),
        }))
    })
}

/// Reads the running licence status as JSON. Free the text with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_license_status(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let report = wait(call, || None, move |call| device.license_status(call))?;
        Ok(serde_json::json!(report))
    })
}

/// Reads one `ConfigSync` group as JSON. Free the text with `bigip_text_free`.
///
/// # Safety
/// The group name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_config_sync_group(
    device: Option<&DeviceHandle>,
    group: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable group name.
    let group = unsafe { text_in(group, "ConfigSync group") };
    json_out(out, error, || {
        let group = group?.to_owned();
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let report = wait(
            call,
            || None,
            move |call| device.config_sync_group(call, &group),
        )?;
        Ok(serde_json::json!(report))
    })
}

fn read_onboarding_extension(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
) -> Outcome<Extension> {
    let device = device
        .ok_or_else(|| invalid("missing device"))?
        .device
        .clone();
    wait(call, || None, move |call| device.onboarding_extension(call))
}

/// Reads the installed Declarative Onboarding extension as JSON. Free the text
/// with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_onboarding_extension(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        Ok(onboarding::extension(&read_onboarding_extension(
            device, call,
        )?))
    })
}

/// Owned observation of the installed Declarative Onboarding extension.
pub struct OnboardingExtensionHandle {
    version: CString,
    schema_current: CString,
    schema_minimum: CString,
}

/// Reads the installed extension without serialising it to JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_extension_read(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OnboardingExtensionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let extension = read_onboarding_extension(device, call)?;
        Ok(OnboardingExtensionHandle {
            version: text(&extension.version),
            schema_current: text(&extension.schema_current),
            schema_minimum: text(&extension.schema_minimum),
        })
    })
}

/// Frees an extension observation. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_extension_free(_: Option<Box<OnboardingExtensionHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_extension_version(
    extension: Option<&OnboardingExtensionHandle>,
) -> *const c_char {
    borrowed(extension.map(|extension| &extension.version))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_extension_schema_current(
    extension: Option<&OnboardingExtensionHandle>,
) -> *const c_char {
    borrowed(extension.map(|extension| &extension.schema_current))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_extension_schema_minimum(
    extension: Option<&OnboardingExtensionHandle>,
) -> *const c_char {
    borrowed(extension.map(|extension| &extension.schema_minimum))
}

/// Shows what a deployment of the document would change, as JSON without the
/// values of the document. Free the text with `bigip_text_free`.
///
/// # Safety
/// The document is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_onboarding_preview(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable document.
    let document = unsafe { text_in(document, "DO declaration") };
    json_out(out, error, || {
        // The error of the parser can show a part of a secret.
        let document: serde_json::Value = serde_json::from_str(document?)
            .map_err(|_| invalid("expected a JSON Declarative Onboarding declaration"))?;
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let preview = wait(
            call,
            || None,
            move |call| device.onboarding_preview(call, &document),
        )?;
        Ok(onboarding::preview(&preview))
    })
}

/// Shows the values of now and after for each native field that the document
/// sets, as JSON. Free the text with `bigip_text_free`.
///
/// # Safety
/// The document is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_onboarding_changes(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable document.
    let document = unsafe { text_in(document, "DO declaration") };
    json_out(out, error, || {
        // The error of the parser can show a part of a secret.
        let document: serde_json::Value = serde_json::from_str(document?)
            .map_err(|_| invalid("expected a JSON Declarative Onboarding declaration"))?;
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let changes = wait(
            call,
            || None,
            move |call| device.onboarding_changes(call, &document),
        )?;
        Ok(onboarding::changes(&changes))
    })
}

/// The copy that traffic uses in the place of a WAF policy or an access
/// profile, and the digest of its state. Both are NULL when there is no copy.
/// The caller frees the key and the text.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_present_copy(
    device: Option<&DeviceHandle>,
    original: Option<&KeyHandle>,
    call: Option<&CallHandle>,
    copy: Out<'_, Option<Box<KeyHandle>>>,
    version: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let original = key_of(original)?.clone();
        found = wait(
            call,
            || None,
            move |call| device.present_copy(call, &original),
        )?;
        Ok(())
    });
    let (key, digest) = found.map_or((None, ptr::null_mut()), |found| {
        let digest = text(&found.version).into_raw();
        (Some(KeyHandle::new(found.key)), digest)
    });
    if let Some(out) = copy {
        out.write(key.map(Box::new));
    }
    match version {
        Some(out) => {
            out.write(digest);
        }
        // SAFETY: `into_raw` gave the pointer above, and no one else has it.
        None if !digest.is_null() => drop(unsafe { CString::from_raw(digest) }),
        None => {}
    }
    result
}

fn read_onboarding_task(
    device: Option<&DeviceHandle>,
    id: &str,
    call: Option<&CallHandle>,
) -> Outcome<Task> {
    let id = TaskId::parse(id)?;
    let device = device
        .ok_or_else(|| invalid("missing device"))?
        .device
        .clone();
    wait(call, || None, move |call| device.onboarding_task(call, &id))
}

/// Reads the result of one Declarative Onboarding task as JSON. Free the text
/// with `bigip_text_free`.
/// # Safety
/// The ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_onboarding_task(
    device: Option<&DeviceHandle>,
    id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable ID.
    let id = unsafe { text_in(id, "DO task ID") };
    json_out(out, error, || {
        Ok(onboarding::task(&read_onboarding_task(device, id?, call)?))
    })
}

/// Owned observation of one Declarative Onboarding task.
pub struct OnboardingTaskHandle {
    id: CString,
    state: TaskState,
    result_code: Option<u16>,
    rolled_back: bool,
    message_id: Option<CString>,
}

/// Reads one task without serialising it to JSON.
/// # Safety
/// The ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_onboarding_task_read(
    device: Option<&DeviceHandle>,
    id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OnboardingTaskHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable ID.
    let id = unsafe { text_in(id, "DO task ID") };
    status(out, error, || {
        let task = read_onboarding_task(device, id?, call)?;
        Ok(OnboardingTaskHandle {
            id: text(task.id.as_str()),
            state: task.state,
            result_code: task.result_code,
            rolled_back: task.rolled_back,
            message_id: task.message_id.as_deref().map(text),
        })
    })
}

/// Frees a task observation. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_free(_: Option<Box<OnboardingTaskHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_id(task: Option<&OnboardingTaskHandle>) -> *const c_char {
    borrowed(task.map(|task| &task.id))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_get_state(task: Option<&OnboardingTaskHandle>) -> u32 {
    // Keep these values in sync with bigip_onboarding_task_state in control.h.
    match task.map(|task| task.state) {
        Some(TaskState::Running) => 1,
        Some(TaskState::Succeeded) => 2,
        Some(TaskState::Failed) => 3,
        Some(TaskState::Unknown) | None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_result_code(
    task: Option<&OnboardingTaskHandle>,
    out: Out<'_, u16>,
) -> bool {
    let (Some(code), Some(out)) = (task.and_then(|task| task.result_code), out) else {
        return false;
    };
    out.write(code);
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_rolled_back(task: Option<&OnboardingTaskHandle>) -> bool {
    task.is_some_and(|task| task.rolled_back)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_onboarding_task_message_id(
    task: Option<&OnboardingTaskHandle>,
) -> *const c_char {
    borrowed(task.and_then(|task| task.message_id.as_ref()))
}

/// Reads the management DNS or NTP singleton as JSON.
///
/// # Safety
/// The service is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_network_settings(
    device: Option<&DeviceHandle>,
    service: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable service name.
    let service = unsafe { text_in(service, "network service") };
    json_out(out, error, || {
        let service = bigip_control::baseline::network::Service::parse(service?)
            .ok_or_else(|| invalid("the network service must be dns or ntp"))?;
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let settings = wait(
            call,
            || None,
            move |call| device.network_settings(call, service),
        )?;
        Ok(serde_json::json!(settings))
    })
}

/// Reads the staged image and boot volume inventory as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_software_inventory(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let inventory = wait(call, || None, move |call| device.software_inventory(call))?;
        Ok(serde_json::json!(inventory))
    })
}

/// Reads the statistics facet for a kind against the supplied configuration view.
/// Free the JSON result with the text-free function.
///
/// # Safety
/// The kind is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_statistics(
    device: Option<&DeviceHandle>,
    view: Option<&ViewHandle>,
    kind: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable kind.
    let kind = unsafe { text_in(kind, "statistics kind") };
    json_out(out, error, || {
        let facet = statistics(device, view, kind?, call)?;
        Ok(bigip_control_protocol::statistics::snapshot(&facet))
    })
}

/// Reads a statistics facet with tagged integers.
///
/// # Safety
/// The kind is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_statistics_tagged(
    device: Option<&DeviceHandle>,
    view: Option<&ViewHandle>,
    kind: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable kind.
    let kind = unsafe { text_in(kind, "statistics kind") };
    json_out(out, error, || {
        let facet = statistics(device, view, kind?, call)?;
        Ok(bigip_control_protocol::statistics::snapshot_tagged(&facet))
    })
}

fn statistics(
    device: Option<&DeviceHandle>,
    view: Option<&ViewHandle>,
    kind: &str,
    call: Option<&CallHandle>,
) -> Outcome<bigip_control::stats::Facet> {
    let device = device
        .ok_or_else(|| invalid("missing device"))?
        .device
        .clone();
    let view = view
        .ok_or_else(|| invalid("missing statistics view"))?
        .view
        .clone();
    let kind = kind.to_owned();
    wait(
        call,
        || None,
        move |call| device.statistics(call, &view, &kind),
    )
}

/// Reads the state that the device reports for each object of a native workload.
/// Free the JSON result with the text-free function.
///
/// # Safety
/// The document and the placement are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_workload_status(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    placement: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises readable text.
    let (document, placement) = unsafe {
        (
            text_in(document, "native workload document"),
            text_in(placement, "placement"),
        )
    };
    json_out(out, error, || {
        let device = device
            .ok_or_else(|| invalid("missing device"))?
            .device
            .clone();
        let workload = super::transaction::native_workload(&device, document?, placement?)?;
        let report = wait(
            call,
            || None,
            move |call| device.workload_status(call, &workload),
        )?;
        Ok(bigip_control_protocol::workload_status::report(&report))
    })
}
