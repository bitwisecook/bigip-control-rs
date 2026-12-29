// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transactions, and the prepared commits of a two-phase commit.

use std::ffi::{CString, c_char};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use bigip_control::application::native::{Document, Placement, Workload, compile};
use bigip_control::baseline::ProvisionLevel;
use bigip_control::blocking;
use bigip_control::secret::SecretToken;
use bigip_control::{Call, Class, Desired, Error as CoreError, Problem};
use serde_json::Value as Json;

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::device::DeviceHandle;
use super::error::{ErrorHandle, ErrorOut, Errors, Outcome, borrowed, done, invalid, status, text};
use super::key::{KeyHandle, key_of};
use super::preview::PreviewHandle;
use super::run::{OutcomeHandle, RunHandle, RunStatusHandle};
use super::value::{CValue, text_in, texts_in, value_in};
/// The draft of a transaction, and its run from admission. The draft is
/// locked only while it changes, so the run answers during a wait.
struct Draft {
    tx: Mutex<blocking::Transaction>,
    run: Mutex<Option<blocking::Run>>,
}

/// A transaction: a draft bound to a device and its journal.
pub struct TransactionHandle {
    draft: Arc<Draft>,
    request_id: CString,
}

impl TransactionHandle {
    pub(super) fn draft(&self) -> Outcome<MutexGuard<'_, blocking::Transaction>> {
        draft(&self.draft)
    }

    pub(super) fn new(tx: blocking::Transaction) -> Self {
        Self {
            request_id: text(tx.request_id()),
            draft: Arc::new(Draft {
                run: Mutex::new(tx.run().cloned()),
                tx: Mutex::new(tx),
            }),
        }
    }
}

/// A transaction has one owner: a second concurrent user gets
/// `bigip.transaction.busy`.
fn draft(draft: &Draft) -> Outcome<MutexGuard<'_, blocking::Transaction>> {
    match draft.tx.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Problem::new(
            Class::Conflict,
            "bigip.transaction.busy",
            "another call uses this transaction: a transaction has one owner",
        )
        .into()),
    }
}

fn submit(tx: &Draft, call: &Call) -> Outcome<blocking::Run> {
    let run = draft(tx)?.submit(call)?;
    *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(run.clone());
    Ok(run)
}

fn run_of(tx: &Draft) -> Option<blocking::Run> {
    tx.run
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub(super) fn edit(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
    work: impl FnOnce(&mut blocking::Transaction) -> Outcome<()>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        work(&mut *draft(&tx.draft)?)
    })
}

// SAFETY: A non-null pointer must point to a readable C string for the call.
unsafe fn request_id_of<'a>(input: *const c_char) -> Outcome<Option<&'a str>> {
    if input.is_null() {
        Ok(None)
    } else {
        // SAFETY: the caller promises a readable string.
        unsafe { text_in(input, "request ID") }.map(Some)
    }
}

/// A transaction on the device. `request_id` can be NULL. No I/O.
///
/// # Safety
/// A non-null request ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_transaction(
    device: Option<&DeviceHandle>,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: a non-null ID is readable for this call.
        let id = unsafe { request_id_of(request_id) }?;
        Ok(TransactionHandle::new(device.device.transaction(id)))
    })
}

/// Plans one module's device-wide provisioning change. No I/O.
///
/// # Safety
/// The module, level and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_provisioning(
    device: Option<&DeviceHandle>,
    module: *const c_char,
    level: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: all non-null text pointers are readable for this call.
        let (module, level, id) = unsafe {
            (
                text_in(module, "module")?,
                text_in(level, "provisioning level")?,
                request_id_of(request_id)?,
            )
        };
        let level = ProvisionLevel::parse(level).ok_or_else(|| {
            invalid("the provisioning level must be none, minimum, nominal or dedicated")
        })?;
        Ok(TransactionHandle::new(
            device.device.provisioning(module, level, id)?,
        ))
    })
}

/// Drafts one management DNS or NTP change from typed settings JSON. No I/O.
///
/// # Safety
/// The settings and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_network_baseline(
    device: Option<&DeviceHandle>,
    settings: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: all non-null text pointers are readable for this call.
        let (settings, id) = unsafe {
            (
                text_in(settings, "management network settings")?,
                request_id_of(request_id)?,
            )
        };
        let settings = serde_json::from_str(settings)
            .map_err(|_| invalid("expected management DNS or NTP settings JSON"))?;
        Ok(TransactionHandle::new(
            device.device.network_baseline(&settings, id)?,
        ))
    })
}

/// Drafts installation of a staged ISO on an inactive boot volume. No I/O.
///
/// # Safety
/// The image, digest, volume and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_software_install(
    device: Option<&DeviceHandle>,
    image: *const c_char,
    sha256: *const c_char,
    volume: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: all non-null text pointers are readable for this call.
        let (image, sha256, volume, id) = unsafe {
            (
                text_in(image, "software image")?,
                text_in(sha256, "software image SHA-256")?,
                text_in(volume, "boot volume")?,
                request_id_of(request_id)?,
            )
        };
        Ok(TransactionHandle::new(
            device.device.software_install(image, sha256, volume, id)?,
        ))
    })
}

/// Drafts a replacement for an expired management password. No I/O.
///
/// The current and replacement tokens must be versioned.
/// # Safety
/// The token fields and any non-null request ID are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_first_contact_password(
    device: Option<&DeviceHandle>,
    current: Option<&crate::secrets::TokenInput>,
    replacement: Option<&crate::secrets::TokenInput>,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let current = current.ok_or_else(|| invalid("missing current credential token"))?;
        let replacement =
            replacement.ok_or_else(|| invalid("missing replacement credential token"))?;
        // SAFETY: the caller promises readable token fields and request ID.
        let (current, replacement, id) = unsafe {
            (
                current.token(),
                replacement.token(),
                request_id_of(request_id)?,
            )
        };
        let current = current.map_err(|error| invalid(error.to_string()))?;
        let replacement = replacement.map_err(|error| invalid(error.to_string()))?;
        Ok(TransactionHandle::new(
            device
                .device
                .first_contact_password(current, replacement, id)?,
        ))
    })
}

/// Plans a Declarative Onboarding deployment from its reviewed JSON and a
/// versioned reference to the document for the secret provider. No I/O.
///
/// # Safety
/// The JSON, optional request ID and fields of the token are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_onboarding(
    device: Option<&DeviceHandle>,
    reviewed: *const c_char,
    token: Option<&crate::secrets::TokenInput>,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let token = token.ok_or_else(|| invalid("missing DO document reference"))?;
        // SAFETY: the caller promises readable text and token fields.
        let (reviewed, token, id) = unsafe {
            (
                text_in(reviewed, "reviewed DO declaration")?,
                token.token(),
                request_id_of(request_id)?,
            )
        };
        let token = token.map_err(|error| invalid(error.to_string()))?;
        let reviewed = serde_json::from_str::<Json>(reviewed)
            .map_err(|_| invalid("expected a JSON Declarative Onboarding declaration"))?;
        Ok(TransactionHandle::new(
            device.device.onboarding_deployment(&reviewed, token, id)?,
        ))
    })
}

/// Plans one device extension package install or uninstall. No I/O.
///
/// # Safety
/// The action, exact package identity and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_extension_package(
    device: Option<&DeviceHandle>,
    action: *const c_char,
    package: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::baseline::extensions::Action;
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (action, package, id) = unsafe {
            (
                text_in(action, "package action")?,
                text_in(package, "package identity")?,
                request_id_of(request_id)?,
            )
        };
        let action = Action::for_package(action, package)?;
        Ok(TransactionHandle::new(
            device.device.extension_package(&action, id),
        ))
    })
}

/// Plans replacement of one exact installed extension RPM. No I/O.
///
/// # Safety
/// The old and new identities and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_extension_upgrade(
    device: Option<&DeviceHandle>,
    previous: *const c_char,
    replacement: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::baseline::extensions::Action;
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (previous, replacement, id) = unsafe {
            (
                text_in(previous, "installed package identity")?,
                text_in(replacement, "replacement package identity")?,
                request_id_of(request_id)?,
            )
        };
        let action = Action::upgrade(previous, replacement)?;
        Ok(TransactionHandle::new(
            device.device.extension_package(&action, id),
        ))
    })
}

/// Plans an install or upgrade bound to the staged RPM's SHA-256 digest. No I/O.
///
/// # Safety
/// The package and digest are readable C strings. The predecessor and request
/// ID are either null or readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_extension_with_digest(
    device: Option<&DeviceHandle>,
    package: *const c_char,
    previous: *const c_char,
    digest: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::{baseline::extensions::Action, files::Digest};
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (package, previous, digest, id) = unsafe {
            let previous = if previous.is_null() {
                None
            } else {
                Some(text_in(previous, "installed package identity")?)
            };
            (
                text_in(package, "staged package identity")?,
                previous,
                text_in(digest, "package SHA-256 digest")?,
                request_id_of(request_id)?,
            )
        };
        let action = match previous {
            Some(previous) => Action::upgrade(previous, package)?,
            None => Action::for_package("install", package)?,
        };
        let digest = Digest::from_hex(digest)?;
        Ok(TransactionHandle::new(
            device
                .device
                .extension_package_with_digest(&action, &digest, id)?,
        ))
    })
}

/// Drafts an unbound iApps LX block from a reviewed template and protected inputs.
///
/// # Safety
/// Text pointers and token fields are readable. The request ID may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapps_lx_creation(
    device: Option<&DeviceHandle>,
    name: *const c_char,
    template: *const c_char,
    generation: u64,
    inputs: Option<&crate::secrets::TokenInput>,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::application::iapps_lx::{BlockId, ReviewedTemplate};
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let inputs = inputs.ok_or_else(|| invalid("missing iApps LX input reference"))?;
        // SAFETY: the caller promises readable text and token fields.
        let (name, template, owner, id, token) = unsafe {
            (
                text_in(name, "iApps LX name")?,
                text_in(template, "template ID")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
                inputs.token(),
            )
        };
        let reviewed = ReviewedTemplate {
            id: BlockId::parse(template)?,
            generation,
        };
        Ok(TransactionHandle::new(device.device.iapps_lx_creation(
            name,
            &reviewed,
            token.map_err(|problem| invalid(problem.to_string()))?,
            owner,
            id,
        )?))
    })
}

/// Drafts replacement of inputs of an existing iApps LX block.
///
/// # Safety
/// Text pointers and token fields are readable. The request ID may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapps_lx_input_update(
    device: Option<&DeviceHandle>,
    block: *const c_char,
    inputs: Option<&crate::secrets::TokenInput>,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::application::iapps_lx::BlockId;
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let inputs = inputs.ok_or_else(|| invalid("missing iApps LX input reference"))?;
        // SAFETY: the caller promises readable text and token fields.
        let (block, owner, id, token) = unsafe {
            (
                text_in(block, "block ID")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
                inputs.token(),
            )
        };
        Ok(TransactionHandle::new(
            device.device.iapps_lx_input_update(
                &BlockId::parse(block)?,
                token.map_err(|problem| invalid(problem.to_string()))?,
                owner,
                id,
            )?,
        ))
    })
}

/// Plans one checked transition of an existing iApps LX workload.
///
/// # Safety
/// The ID, action, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapps_lx_lifecycle(
    device: Option<&DeviceHandle>,
    block_id: *const c_char,
    action: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::application::iapps_lx::{BlockId, Lifecycle};
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (block, action, owner, id) = unsafe {
            (
                text_in(block_id, "block ID")?,
                text_in(action, "lifecycle action")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let action = Lifecycle::parse(action)
            .ok_or_else(|| invalid("the iApps LX action must be activate, deactivate or delete"))?;
        Ok(TransactionHandle::new(device.device.iapps_lx_lifecycle(
            &BlockId::parse(block)?,
            action,
            owner,
            id,
        )?))
    })
}

/// Plans creation of a classic iApp from a reviewed template and protected input reference.
///
/// # Safety
/// Text pointers and token fields are readable. The request ID may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapp_creation(
    device: Option<&DeviceHandle>,
    name: *const c_char,
    template: *const c_char,
    generation: u64,
    parameters: Option<&crate::secrets::TokenInput>,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: forwarded caller guarantees for the C text pointers.
    unsafe {
        iapp_deployment(
            device,
            (name, template, generation, parameters, owner, request_id),
            out,
            error,
            false,
        )
    }
}

/// Plans reconfiguration of a classic iApp from a reviewed template and protected input reference.
///
/// # Safety
/// Text pointers and token fields are readable. The request ID may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapp_reconfiguration(
    device: Option<&DeviceHandle>,
    name: *const c_char,
    template: *const c_char,
    generation: u64,
    parameters: Option<&crate::secrets::TokenInput>,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: forwarded caller guarantees for the C text pointers.
    unsafe {
        iapp_deployment(
            device,
            (name, template, generation, parameters, owner, request_id),
            out,
            error,
            true,
        )
    }
}

type IappDeploymentInput<'a> = (
    *const c_char,
    *const c_char,
    u64,
    Option<&'a crate::secrets::TokenInput>,
    *const c_char,
    *const c_char,
);

unsafe fn iapp_deployment(
    device: Option<&DeviceHandle>,
    (name, template, generation, parameters, owner, request_id): IappDeploymentInput<'_>,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
    reconfigure: bool,
) -> u32 {
    use bigip_control::application::iapps::{Name, ReviewedTemplate};
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let parameters = parameters.ok_or_else(|| invalid("missing iApp parameter reference"))?;
        // SAFETY: the caller promises readable text and token fields.
        let (name, template, owner, id, token) = unsafe {
            (
                text_in(name, "iApp name")?,
                text_in(template, "template path")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
                parameters.token(),
            )
        };
        let reviewed = ReviewedTemplate {
            path: template.into(),
            generation,
        };
        let name = Name::parse(name)?;
        let token = token.map_err(|error| invalid(error.to_string()))?;
        let transaction = if reconfigure {
            device
                .device
                .iapp_reconfiguration(&name, &reviewed, token, owner, id)?
        } else {
            device
                .device
                .iapp_creation(&name, &reviewed, token, owner, id)?
        };
        Ok(TransactionHandle::new(transaction))
    })
}

/// Plans retirement of one classic iApp service. No I/O.
///
/// # Safety
/// The name, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_iapp_retirement(
    device: Option<&DeviceHandle>,
    name: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::application::iapps::Name;
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (name, owner, id) = unsafe {
            (
                text_in(name, "iApp name")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        Ok(TransactionHandle::new(device.device.iapp_retirement(
            &Name::parse(name)?,
            owner,
            id,
        )?))
    })
}

/// Plans a Declarative API workload. No I/O.
///
/// # Safety
/// The document, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_declared_workload(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (document, owner, id) = unsafe {
            (
                text_in(document, "Declarative API workload document")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let declaration = bigip_control::application::declared::Declaration::parse(document)?;
        Ok(TransactionHandle::new(device.device.declared_workload(
            &declaration,
            owner,
            id,
        )?))
    })
}

/// Drafts deployment for one AS3 tenant. No I/O.
///
/// # Safety
/// The document, tenant, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_as3_workload(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    tenant: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (document, tenant, owner, id) = unsafe {
            (
                text_in(document, "AS3 declaration")?,
                text_in(tenant, "AS3 tenant")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let json = serde_json::from_str(document).map_err(|_| invalid("invalid AS3 JSON"))?;
        let declaration = bigip_control::application::as3::Declaration::from_json(json)
            .map_err(|_| invalid("invalid AS3 declaration"))?;
        Ok(TransactionHandle::new(device.device.as3_workload(
            &declaration,
            tenant,
            owner,
            id,
        )?))
    })
}

/// Plans irreversible retirement of a Declarative API application. No I/O.
///
/// # Safety
/// The path, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_declared_retirement(
    device: Option<&DeviceHandle>,
    path: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    use bigip_control::application::declared::ApplicationPath;
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable text.
        let (path, owner, id) = unsafe {
            (
                text_in(path, "Declarative API application path")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let path = path
            .parse::<ApplicationPath>()
            .map_err(|error| invalid(error.to_string()))?;
        Ok(TransactionHandle::new(
            device.device.declared_retirement(&path, owner, id)?,
        ))
    })
}

/// Compiles a native workload document for a device.
pub(super) fn native_workload(
    device: &blocking::Device,
    document: &str,
    placement: &str,
) -> Outcome<Workload> {
    let placement = serde_json::from_str::<Placement>(placement)
        .map_err(|_| invalid("expected a JSON mapping of workload roles to authorities"))?;
    Ok(compile(
        &Document::parse(document)?,
        device.authority(),
        &placement,
    )?)
}

/// Plans a native workload document with its role-to-authority placement.
/// The device binds the document to its authority and owner. No I/O.
///
/// # Safety
/// The document, placement and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_workload(
    device: Option<&DeviceHandle>,
    document: *const c_char,
    placement: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: all non-null text pointers are readable for this call.
        let (document, placement, id) = unsafe {
            (
                text_in(document, "native workload document")?,
                text_in(placement, "placement")?,
                request_id_of(request_id)?,
            )
        };
        let workload = native_workload(&device.device, document, placement)?;
        Ok(TransactionHandle::new(
            device.device.workload(&workload, id)?,
        ))
    })
}

/// Sets when the run audits a commit: `on-recovery`, the default, or
/// `always`, which also audits a commit with no failure. No I/O.
///
/// # Safety
/// The policy is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_audit(
    tx: Option<&TransactionHandle>,
    policy: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let name = unsafe { text_in(policy, "audit policy") }?;
        let policy = bigip_control::AuditPolicy::parse(name)
            .ok_or_else(|| invalid(format!("no audit policy {name}: on-recovery or always")))?;
        tx.set_audit(policy);
        Ok(())
    })
}

/// Changes objects for an owner. A claim of another owner is a blocker of
/// the preview; without an owner, a transaction changes only unclaimed
/// objects. No I/O.
///
/// # Safety
/// The owner is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_owner(
    tx: Option<&TransactionHandle>,
    owner: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let owner = unsafe { text_in(owner, "owner") }?;
        tx.set_owner(owner);
        Ok(())
    })
}

/// A transaction from the stored form of a preview. Qualify reads again.
///
/// # Safety
/// The stored form is a readable C string of JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_restore(
    device: Option<&DeviceHandle>,
    stored: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises a readable string.
        let stored = unsafe { text_in(stored, "stored preview") }?;
        let stored: Json =
            serde_json::from_str(stored).map_err(|e| invalid(format!("stored preview: {e}")))?;
        Ok(TransactionHandle::new(device.device.restore(&stored)?))
    })
}

/// Frees a transaction. A draft without a submit is discarded; a run that
/// was submitted continues. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_free(_: Option<Box<TransactionHandle>>) {}

/// The request ID.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_request_id(tx: Option<&TransactionHandle>) -> *const c_char {
    borrowed(tx.map(|t| &t.request_id))
}

/// # Safety
/// The path has `count` readable texts.
unsafe fn path_in(path: *const *const c_char, count: usize) -> Outcome<Vec<String>> {
    // SAFETY: the caller promises it.
    let path = unsafe { texts_in(path, count) }?;
    if path.is_empty() {
        return Err(invalid("a path has at least one field"));
    }
    Ok(path)
}

/// Sets a field. A null is not a value: give the field back its default with
/// `bigip_transaction_clear()`.
///
/// # Safety
/// The path has `path_count` readable texts, and the value is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    value: Option<&CValue>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, value) = unsafe {
            (
                path_in(path, path_count)?,
                value_in(value.ok_or_else(|| invalid("missing value"))?)?,
            )
        };
        let value =
            value.ok_or_else(|| invalid("a null is not a value: use bigip_transaction_clear"))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.set(key_of(key)?, &path, value);
        Ok(())
    })
}

/// Gives a field back its default.
///
/// # Safety
/// The path has `path_count` readable texts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_clear(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable path.
        let path = unsafe { path_in(path, path_count) }?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.clear(key_of(key)?, &path);
        Ok(())
    })
}

/// A value that is known only after another resource applies. Qualify
/// refuses until a later edit gives the value.
///
/// # Safety
/// The path has `path_count` readable texts, and the source is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_pending(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    source: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, source) = unsafe { (path_in(path, path_count)?, text_in(source, "source")?) };
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.pending(key_of(key)?, &path, source);
        Ok(())
    })
}

/// A field with its value, for an add and a converge. A non-null `pending`
/// is a value that another resource gives later; then `value` is not read.
#[repr(C)]
pub struct CFieldValue {
    name: *const c_char,
    value: CValue,
    pending: *const c_char,
}

/// # Safety
/// The array has `count` readable fields.
unsafe fn fields_in<'a>(fields: *const CFieldValue, count: usize) -> Outcome<&'a [CFieldValue]> {
    // SAFETY: the caller promises it.
    unsafe { array(fields, count, "invalid fields") }.map_err(|e| invalid(e.to_string()))
}

/// Creates an object with these fields.
///
/// # Safety
/// The array has `field_count` readable fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_add(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut values = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let (name, value) = unsafe { (text_in(field.name, "name")?, value_in(&field.value)?) };
            let value = value.ok_or_else(|| invalid(format!("{name} has no value")))?;
            values.push((name.to_owned(), value));
        }
        tx.add(key_of(key)?, values);
        Ok(())
    })
}

/// Deletes an object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_delete(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.delete(key_of(key)?);
        Ok(())
    })
}

/// Sets how the change of an owner that traffic uses, a WAF policy or an
/// access profile, goes into effect: `copy` or `in-place`. With `in-place`
/// the store and the apply run before the switch, and the preview lists the
/// owner in its in-place list.
///
/// # Safety
/// The mode is a readable text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_activation(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    mode: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable text.
        let text = unsafe { text_in(mode, "mode")? };
        let mode = bigip_control::Activation::parse(text)
            .ok_or_else(|| invalid(format!("no activation {text}: copy or in-place")))?;
        tx.activation(key_of(key)?, mode);
        Ok(())
    })
}

/// Makes each managed field have its desired value: a value, a null (NONE)
/// or a pending value. A managed field with no desired value is cleared, and
/// a field that is not managed does not change. NULL `managed` manages
/// exactly the fields given.
///
/// # Safety
/// The arrays have their counts of readable items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_converge(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    managed: *const *const c_char,
    managed_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut desired = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let name = unsafe { text_in(field.name, "name") }?.to_owned();
            let value = if field.pending.is_null() {
                // SAFETY: as for the array.
                match unsafe { value_in(&field.value) }? {
                    Some(value) => Desired::Value(value),
                    None => Desired::Null,
                }
            } else {
                // SAFETY: a non-null source is readable.
                Desired::Pending(unsafe { text_in(field.pending, "source") }?.into())
            };
            desired.push((name, value));
        }
        let managed = if managed.is_null() {
            desired.iter().map(|(name, _)| name.clone()).collect()
        } else {
            // SAFETY: the caller promises readable names.
            unsafe { texts_in(managed, managed_count) }?
        };
        tx.converge(key_of(key)?, desired, managed);
        Ok(())
    })
}

/// Sets a field for a secret to a token. The value exists only in the
/// driver, which gets it from the resolver of the providers.
///
/// # Safety
/// The path has `path_count` readable texts, and the token and its texts
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_secret(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    token: Option<&crate::secrets::TokenInput>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let path = unsafe { path_in(path, path_count) }?;
        // SAFETY: as for the path.
        let token: SecretToken = unsafe { token.ok_or_else(|| invalid("missing token"))?.token() }
            .map_err(|e| invalid(e.to_string()))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.secret(key_of(key)?, &path, token);
        Ok(())
    })
}

/// The stored form of the preview, as JSON with no secret. Free it with
/// `bigip_text_free()`. `bigip_device_restore()` qualifies it again.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_stored(
    tx: Option<&TransactionHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut stored = None;
    let result = done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        stored = Some(text(&draft(&tx.draft)?.stored().to_string()));
        Ok(())
    });
    if let Some(out) = out {
        out.write(stored.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

fn io<T: Send + 'static>(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    work: impl FnOnce(&Draft, &Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
    let shared = Arc::clone(&tx.draft);
    let waited = Arc::clone(&tx.draft);
    wait(
        call,
        move || run_of(&waited).map(|r| r.id().to_owned()),
        move |call| work(&shared, call),
    )
}

/// Reads the baseline of each object that the edits name.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_load(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || io(tx, call, |tx, call| draft(tx)?.load(call)))
}

/// Runs native AS3 comparison, which can record state on the device, then loads the baseline.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_compare(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || io(tx, call, |tx, call| draft(tx)?.compare(call)))
}

/// The pure preview. It does no I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_preview(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        Ok(PreviewHandle::new(&draft(&tx.draft)?.preview()))
    })
}

/// Every reason why the end result of the edits is not valid. Pure.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_check(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<Errors>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        let problems = draft(&tx.draft)?.check();
        Ok(Errors(
            problems
                .into_iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p)))
                .collect(),
        ))
    })
}

/// Accepts the steps of the plan that have no inverse. Without this, submit
/// and commit refuse such a plan with `bigip.qualify.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_irreversible();
        Ok(())
    })
}

/// Accepts an ordered plan: a change that no single driver carries runs as
/// ordered groups, each in its own native transaction. Without this, submit
/// and commit refuse such a plan with `bigip.plan.ordered`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_ordered(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_ordered();
        Ok(())
    })
}

/// Refuses every step of the plan that has no inverse, also after an
/// accept, with `bigip.call.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_forbid_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.forbid_irreversible();
        Ok(())
    })
}

/// Reads the footprint again and checks it. No effect.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_qualify(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let preview = io(tx, call, |tx, call| draft(tx)?.qualify(call))?;
        Ok(PreviewHandle::new(&preview))
    })
}

/// Finds the run that the request ID already has for the same change. The
/// output is NULL if the journal has none.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_find_run(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        found = io(tx, call, |tx, _| {
            let run = draft(tx)?.find_run()?;
            if run.is_some() {
                tx.run
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone_from(&run);
            }
            Ok(run)
        })?
        .map(|run| Box::new(RunHandle::new(run)));
        Ok(())
    });
    if let Some(out) = out {
        out.write(found);
    }
    result
}

/// Qualifies, admits with the request ID, and gives the run without a wait.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_submit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || io(tx, call, submit).map(RunHandle::new))
}

/// Submits, then waits for the outcome. When the limit passes before the
/// admission, the request ends; after it, the run continues, and
/// `bigip_transaction_run()` gives its handle.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_commit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| submit(tx, call)?.outcome(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Locks, runs each step before the switch, and stops before it. The
/// handle renews the locks until commit, stop, free or the hold limit.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_prepare(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreparedHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| {
            let prepared = draft(tx)?.prepare(call)?;
            *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(prepared.run().clone());
            Ok(prepared)
        })
        .map(PreparedHandle::new)
    })
}

/// Sets how long a prepared transaction waits for the program before it
/// aborts, in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_set_hold_limit(
    tx: Option<&TransactionHandle>,
    seconds: u64,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.set_hold_limit(std::time::Duration::from_secs(seconds));
        Ok(())
    })
}

/// A prepared transaction. Commit or stop uses it up.
pub struct PreparedHandle {
    prepared: Mutex<Option<blocking::Prepared>>,
    run: blocking::Run,
    preview: bigip_control::Preview,
}

impl PreparedHandle {
    pub(super) fn new(prepared: blocking::Prepared) -> Self {
        Self {
            run: prepared.run().clone(),
            preview: prepared.preview().clone(),
            prepared: Mutex::new(Some(prepared)),
        }
    }

    pub(super) fn take(&self) -> Outcome<blocking::Prepared> {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                Problem::new(
                    Class::Conflict,
                    "bigip.prepare.done",
                    "the prepared transaction was committed or stopped already",
                )
                .into()
            })
    }
}

/// Frees a prepared transaction. Without a commit or a stop, its locks
/// expire, and the hold limit aborts the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_free(_: Option<Box<PreparedHandle>>) {}

/// The run of a prepared transaction.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_run(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = prepared.map(|p| RunHandle::new(p.run.clone()));
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// The qualified preview that the run prepared.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_preview(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
) -> bool {
    let preview = prepared.map(|p| PreviewHandle::new(&p.preview));
    let found = preview.is_some();
    if let Some(out) = out {
        out.write(preview.map(Box::new));
    }
    found
}

/// Sends the switch, then waits for the outcome. The limit ends the wait,
/// never the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_commit(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let id = prepared.run.id().to_owned();
        let taken = prepared.take()?;
        wait(call, move || Some(id), move |_| taken.commit(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Aborts before the switch and gives up the locks.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_stop(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let taken = prepared.take()?;
        let status = wait(call, || None, move |_| taken.stop())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// The run, from admission. Returns false before it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_run(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = tx.and_then(|t| run_of(&t.draft)).map(RunHandle::new);
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}
