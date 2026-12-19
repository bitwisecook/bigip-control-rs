// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Adoptions and ownership claims.

use std::ffi::{CString, c_char};

use bigip_control::ObjectRef;

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::device::DeviceHandle;
use super::error::{ErrorOut, Outcome, borrowed, invalid, status, text};
use super::key::{KeyHandle, key_of};
use super::value::{text_in, texts_in};
use super::view::ViewHandle;
/// What an adoption or a relinquishment records, and the limit of its wait.
#[repr(C)]
pub struct AdoptionOptions {
    owner: *const c_char,
    managed: *const *const c_char,
    managed_count: usize,
    actor: *const c_char,
    approval: *const c_char,
    expected: Option<&'static ViewHandle>,
    call: Option<&'static CallHandle>,
}

/// # Safety
/// The texts of the options are readable.
unsafe fn adoption_in(options: Option<&AdoptionOptions>) -> Outcome<bigip_control::Adoption> {
    let options = options.ok_or_else(|| invalid("missing adoption"))?;
    let text_or_empty = |value: *const c_char, what: &str| -> Outcome<String> {
        if value.is_null() {
            Ok(String::new())
        } else {
            // SAFETY: a non-null text is readable.
            Ok(unsafe { text_in(value, what) }?.to_owned())
        }
    };
    Ok(bigip_control::Adoption {
        owner: text_or_empty(options.owner, "owner")?,
        // SAFETY: the caller promises readable texts.
        managed: unsafe { texts_in(options.managed, options.managed_count) }?,
        actor: text_or_empty(options.actor, "actor")?,
        approval: text_or_empty(options.approval, "approval")?,
    })
}

/// # Safety
/// The keys are `count` readable handles.
unsafe fn keys_in(keys: *const Option<&KeyHandle>, count: usize) -> Outcome<Vec<ObjectRef>> {
    // SAFETY: the caller promises it.
    unsafe { array(keys, count, "invalid keys") }
        .map_err(|e| invalid(e.to_string()))?
        .iter()
        .map(|k| key_of(*k).cloned())
        .collect()
}

/// The claims of a call: one for each key, or none.
pub struct ClaimsHandle(Vec<Option<ClaimHandle>>);

/// One ownership claim, as C reads it.
pub struct ClaimHandle {
    authority: CString,
    key: KeyHandle,
    owner: CString,
    managed: Vec<CString>,
    revision: Option<u64>,
    digest: CString,
    actor: CString,
    approval: CString,
    at: u64,
}

impl ClaimHandle {
    pub(super) fn new(claim: &bigip_control::journal::Claim) -> Outcome<Self> {
        let key = claim
            .object()
            .ok_or_else(|| invalid("a claim has a key that does not parse"))?;
        Ok(Self {
            authority: text(&claim.authority),
            key: KeyHandle::new(key),
            owner: text(&claim.owner),
            managed: claim.managed.iter().map(|m| text(m)).collect(),
            revision: claim.revision,
            digest: text(&claim.digest),
            actor: text(&claim.actor),
            approval: text(&claim.approval),
            at: claim.at,
        })
    }
}

fn claims_out(
    claims: impl IntoIterator<Item = Option<bigip_control::journal::Claim>>,
) -> Outcome<ClaimsHandle> {
    claims
        .into_iter()
        .map(|c| c.as_ref().map(ClaimHandle::new).transpose())
        .collect::<Outcome<_>>()
        .map(ClaimsHandle)
}

/// Records ownership claims of existing objects, with no change to their
/// fields: the live revision, the managed fields, the actor and the approval.
/// With `expected`, each object must be as that view read it. All claims are
/// written, or none.
///
/// # Safety
/// The keys are `key_count` readable handles, and the texts of the options
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_adopt(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    options: Option<&AdoptionOptions>,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable input.
        let (keys, adoption) = unsafe { (keys_in(keys, key_count)?, adoption_in(options)?) };
        let expected = options.and_then(|o| o.expected).map(|v| v.view.clone());
        let call = options.and_then(|o| o.call);
        let device = device.device.clone();
        let claims = wait(
            call,
            || None,
            move |call| device.adopt(call, &keys, &adoption, expected.as_ref()),
        )?;
        claims_out(claims.into_iter().map(Some))
    })
}

/// The ownership claim of each key, or none. Reads the journal only.
///
/// # Safety
/// The keys are `key_count` readable handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_claims(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable keys.
        let keys = unsafe { keys_in(keys, key_count) }?;
        claims_out(device.device.claims(&keys)?)
    })
}

/// Ends the management of objects by their owner, and leaves the objects in
/// place. Refused while a run that is not final changes one. The managed
/// fields and the expected view of the options are not used.
///
/// # Safety
/// The keys are `key_count` readable handles, and the texts of the options
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_relinquish(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    options: Option<&AdoptionOptions>,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable input.
        let (keys, mut adoption) = unsafe { (keys_in(keys, key_count)?, adoption_in(options)?) };
        adoption.managed.clear();
        claims_out(
            device
                .device
                .relinquish(&keys, &adoption)?
                .into_iter()
                .map(Some),
        )
    })
}

/// Frees claims. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_free(_: Option<Box<ClaimsHandle>>) {}

/// The number of entries: one for each key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_count(claims: Option<&ClaimsHandle>) -> usize {
    claims.map_or(0, |c| c.0.len())
}

/// The claim of an entry, or NULL when its object has none.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_at(
    claims: Option<&ClaimsHandle>,
    index: usize,
) -> Option<&ClaimHandle> {
    claims.and_then(|c| c.0.get(index)).and_then(Option::as_ref)
}

/// The authority of a claim.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_authority(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.authority))
}

/// The key of the object, lent until the claims are freed.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_key(claim: Option<&ClaimHandle>) -> Option<&KeyHandle> {
    claim.map(|c| &c.key)
}

/// The owner.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_owner(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.owner))
}

/// The number of managed fields. None is the full object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_managed_count(claim: Option<&ClaimHandle>) -> usize {
    claim.map_or(0, |c| c.managed.len())
}

/// A managed field by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_managed_at(
    claim: Option<&ClaimHandle>,
    index: usize,
) -> *const c_char {
    borrowed(claim.and_then(|c| c.managed.get(index)))
}

/// The revision of the object when the owner adopted it. False when the
/// source gave none.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_revision(
    claim: Option<&ClaimHandle>,
    revision: Out<'_, u64>,
) -> bool {
    let (Some(r), Some(out)) = (claim.and_then(|c| c.revision), revision) else {
        return false;
    };
    out.write(r);
    true
}

/// The digest of the object when the owner adopted it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_digest(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.digest))
}

/// Who adopted it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_actor(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.actor))
}

/// The approval of the adoption.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_approval(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.approval))
}

/// Seconds since 1970 of the adoption.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_at(claim: Option<&ClaimHandle>) -> u64 {
    claim.map_or(0, |c| c.at)
}
