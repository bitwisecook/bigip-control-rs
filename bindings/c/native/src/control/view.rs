// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Views and their observations.

use std::collections::BTreeMap;
use std::ffi::{CString, c_char};

use bigip_control::application::declared::document_view;
use bigip_control::inventory::Classification;
use bigip_control::model::{NativeObjects, dynamic, native_objects};
use bigip_control::{FieldState, ObjectRef, Observation, Presence, Problem};
use bigip_control_protocol::model::ViewMessage;

use crate::ffi::Out;

use super::connection::encode;
use super::error::{ErrorOut, borrowed, done, invalid, status, text, text_out};
use super::key::KeyHandle;
use super::lent::Lent;
use super::preview::copy;
use super::value::{CValue, OwnedValue, VALUE_TEXT, optional, text_in, texts_in};

/// The state of a field.
pub const FIELD_KNOWN: u32 = 0;
pub const FIELD_NULL: u32 = 1;
pub const FIELD_UNSET: u32 = 2;
pub const FIELD_UNREAD: u32 = 3;
pub const FIELD_OPAQUE: u32 = 4;

/// One field of an observation, as C reads it.
#[repr(C)]
pub struct CField {
    name: *const c_char,
    state: u32,
    value: CValue,
}

struct FieldHandle {
    view: CField,
    name: CString,
    _value: OwnedValue,
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum ClassificationKind {
    Unknown = 0,
    System = 1,
    User = 2,
}

/// Object classification with evidence lent by the observation.
#[repr(C)]
pub struct CClassification {
    kind: ClassificationKind,
    field: *const c_char,
    source: *const c_char,
    revision: u64,
    has_revision: bool,
}

struct ClassificationHandle {
    kind: ClassificationKind,
    field: CString,
    source: CString,
    revision: Option<u64>,
}

impl ClassificationHandle {
    fn new(classification: Classification<'_>) -> Option<Self> {
        let (kind, evidence) = match classification {
            Classification::System(evidence) => (ClassificationKind::System, evidence),
            Classification::User(evidence) => (ClassificationKind::User, evidence),
            _ => return None,
        };
        let provenance = evidence.provenance();
        Some(Self {
            kind,
            field: text(evidence.field()),
            source: text(&provenance.source),
            revision: provenance.revision,
        })
    }

    fn lend(&self) -> CClassification {
        CClassification {
            kind: self.kind,
            field: self.field.as_ptr(),
            source: self.source.as_ptr(),
            revision: self.revision.unwrap_or_default(),
            has_revision: self.revision.is_some(),
        }
    }
}

/// The facts about one object from one source.
pub struct ObservationHandle {
    key: KeyHandle,
    source: CString,
    present: bool,
    absent: bool,
    revision: Option<u64>,
    classification: Option<ClassificationHandle>,
    fields: Vec<FieldHandle>,
    parts: Vec<(CString, ObservationHandle)>,
    /// The nested blocks of each field.
    blocks: Vec<(CString, Vec<ObservationHandle>)>,
    /// The source of each field that another driver gave.
    sources: Vec<(String, CString)>,
}

impl FieldHandle {
    pub(super) fn new(name: &str, state: &FieldState) -> Self {
        let name = text(name);
        let (state, value) = match state {
            FieldState::Known { value, .. } => (FIELD_KNOWN, OwnedValue::of(value)),
            FieldState::ExplicitNull => (FIELD_NULL, OwnedValue::none()),
            FieldState::Unset => (FIELD_UNSET, OwnedValue::none()),
            FieldState::Unread(_) => (FIELD_UNREAD, OwnedValue::none()),
            FieldState::Opaque(raw) => (FIELD_OPAQUE, OwnedValue::texted(VALUE_TEXT, raw)),
        };
        let view = CField {
            name: name.as_ptr(),
            state,
            value: copy(&value.view),
        };
        Self {
            view,
            name,
            _value: value,
        }
    }
}

impl ObservationHandle {
    pub(super) fn new(observation: &Observation) -> Self {
        Self::with_classification(observation, Classification::of(observation))
    }

    pub(super) fn with_classification(
        observation: &Observation,
        classification: Classification<'_>,
    ) -> Self {
        let fields = observation
            .fields
            .iter()
            .map(|(name, state)| FieldHandle::new(name, state))
            .collect();
        Self {
            sources: observation
                .sources
                .iter()
                .map(|(name, p)| (name.to_string(), text(&p.source)))
                .collect(),
            key: KeyHandle::new(observation.key.clone()),
            source: text(&observation.provenance.source),
            present: observation.presence == Presence::Present,
            absent: observation.presence == Presence::Absent,
            revision: observation.provenance.revision,
            classification: ClassificationHandle::new(classification),
            fields,
            parts: observation
                .parts
                .iter()
                .map(|(name, part)| (text(name), Self::new(part)))
                .collect(),
            blocks: observation
                .blocks
                .iter()
                .map(|(field, blocks)| (text(field), blocks.iter().map(Self::new).collect()))
                .collect(),
        }
    }
}

/// One field that two drivers of a device give with different values.
#[repr(C)]
pub struct CDifference {
    key: *const KeyHandle,
    field: *const c_char,
    kept_source: *const c_char,
    kept: *const CField,
    source: *const c_char,
    other: *const CField,
}

/// A difference and the storage that its pointers lend. Each pointer points
/// to the heap, so a move of the handle keeps them valid.
struct DifferenceHandle {
    view: CDifference,
    _key: Box<KeyHandle>,
    _field: CString,
    _kept_source: CString,
    _kept: Option<Box<FieldHandle>>,
    _source: CString,
    _other: Box<FieldHandle>,
}

impl DifferenceHandle {
    pub(super) fn new(
        difference: &bigip_control::SourceDifference<'_>,
        source: &bigip_control::Provenance,
        state: &FieldState,
    ) -> Self {
        let key = Box::new(KeyHandle::new(difference.key.clone()));
        let field = text(difference.field);
        let kept_source = text(&difference.source.source);
        let kept = difference
            .kept
            .map(|state| Box::new(FieldHandle::new(difference.field, state)));
        let other_source = text(&source.source);
        let other = Box::new(FieldHandle::new(difference.field, state));
        Self {
            view: CDifference {
                key: &raw const *key,
                field: field.as_ptr(),
                kept_source: kept_source.as_ptr(),
                kept: kept
                    .as_ref()
                    .map_or(std::ptr::null(), |k| &raw const k.view),
                source: other_source.as_ptr(),
                other: &raw const other.view,
            },
            _key: key,
            _field: field,
            _kept_source: kept_source,
            _kept: kept,
            _source: other_source,
            _other: other,
        }
    }
}

/// A loaded view. It never changes, and access does no I/O.
pub struct ViewHandle {
    refused: Vec<CString>,
    authority: CString,
    observations: Vec<ObservationHandle>,
    differences: Vec<DifferenceHandle>,
    /// The object of each resource, for a view of a document.
    declared: Vec<Result<KeyHandle, Problem>>,
    /// The objects of each block, for a view of an onboarding document.
    blocks: BTreeMap<String, Vec<Result<KeyHandle, Problem>>>,
    /// The view itself, for a call that compares with it, such as an adoption.
    pub(super) view: bigip_control::View,
    pub(super) lent: Lent,
}

impl ViewHandle {
    pub(super) fn new(view: &bigip_control::View) -> Self {
        Self {
            differences: view
                .differences()
                .iter()
                .flat_map(|d| {
                    d.others
                        .iter()
                        .map(move |(source, state)| DifferenceHandle::new(d, source, state))
                })
                .collect(),
            authority: text(view.authority()),
            observations: view
                .observations()
                .values()
                .map(ObservationHandle::new)
                .collect(),
            declared: Vec::new(),
            blocks: BTreeMap::new(),
            view: view.clone(),
            lent: Lent::default(),
            refused: view.refused().keys().map(|k| text(&k.path())).collect(),
        }
    }
}

impl ViewHandle {
    /// The native objects of a document, with those of each block.
    pub(super) fn native(found: NativeObjects) -> Self {
        let blocks = found.blocks.into_iter().map(|(block, own)| {
            let own = own.into_iter().map(|one| one.map(KeyHandle::new));
            (block, own.collect())
        });
        Self {
            blocks: blocks.collect(),
            ..Self::new(&found.view)
        }
    }
}

/// The number of kinds that the device refused in a partial load.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_refused_count(view: Option<&ViewHandle>) -> usize {
    view.map_or(0, |view| view.refused.len())
}

/// One kind that the device refused, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_refused_at(view: Option<&ViewHandle>, index: usize) -> *const c_char {
    borrowed(view.and_then(|view| view.refused.get(index)))
}

/// The view of a document of the Declarative API, without I/O.
///
/// # Safety
/// The document is a readable C string, and so is the authority if it is not
/// NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_declared_view(
    authority: *const c_char,
    document: *const c_char,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (authority, document) = unsafe {
            (
                optional(authority, "authority")?,
                text_in(document, "document")?,
            )
        };
        // The error of the parser can have a value of the document.
        let document =
            serde_json::from_str(document).map_err(|_| invalid("the document is not JSON"))?;
        let found = document_view(authority.unwrap_or_default(), &document)?;
        let declared = found.objects.into_iter();
        Ok(ViewHandle {
            declared: declared.map(|object| object.map(KeyHandle::new)).collect(),
            ..ViewHandle::new(&found.view)
        })
    })
}

/// The object with a full path and one of some kinds.
///
/// # Safety
/// The path is a readable C string, and `kinds` has `count` of them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_named<'v>(
    view: Option<&'v ViewHandle>,
    kinds: *const *const c_char,
    count: usize,
    path: *const c_char,
    out: Out<'_, Option<&'v KeyHandle>>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        let view = view.ok_or_else(|| invalid("missing view"))?;
        // SAFETY: the caller promises readable strings.
        let (kinds, path) = unsafe { (texts_in(kinds, count)?, text_in(path, "path")?) };
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let object = dynamic::named(&view.view, &kinds, path)?;
        let own = view.observations.iter();
        found = own
            .map(|one| &one.key)
            .find(|key| key.key == *object.reference());
        Ok(())
    });
    if let Some(out) = out {
        out.write(found);
    }
    result
}

/// The object of a resource, by the index of the resource in its document.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_declared<'v>(
    view: Option<&'v ViewHandle>,
    index: usize,
    out: Out<'_, Option<&'v KeyHandle>>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        let view = view.ok_or_else(|| invalid("missing view"))?;
        let object = view
            .declared
            .get(index)
            .ok_or_else(|| invalid("the view has no resource with this index"))?;
        found = Some(object.as_ref().map_err(Clone::clone)?);
        Ok(())
    });
    if let Some(out) = out {
        out.write(found);
    }
    result
}

/// The view of the native objects that an engine document sets, without I/O.
///
/// # Safety
/// The engine and the document are readable C strings, and so are the authority
/// and the device if they are not NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_view(
    engine: *const c_char,
    authority: *const c_char,
    document: *const c_char,
    device: *const c_char,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (engine, authority, document, device) = unsafe {
            (
                text_in(engine, "engine")?,
                optional(authority, "authority")?,
                text_in(document, "document")?,
                optional(device, "device")?,
            )
        };
        // The error of the parser can have a value of the document.
        let document =
            serde_json::from_str(document).map_err(|_| invalid("the document is not JSON"))?;
        let found = native_objects(engine, authority.unwrap_or_default(), &document, device)?;
        found
            .map(ViewHandle::native)
            .ok_or_else(|| invalid("only a document of do or declarative-api has native objects"))
    })
}

/// An object of a block, by the JSON pointer of the block. After the last one
/// it succeeds with NULL.
///
/// # Safety
/// The pointer is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_document_object<'v>(
    view: Option<&'v ViewHandle>,
    pointer: *const c_char,
    index: usize,
    out: Out<'_, Option<&'v KeyHandle>>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        // SAFETY: the caller promises a readable string.
        let pointer = unsafe { text_in(pointer, "pointer") }?;
        let view = view.ok_or_else(|| invalid("missing view"))?;
        let own = view.blocks.get(pointer).and_then(|own| own.get(index));
        if let Some(object) = own {
            found = Some(object.as_ref().map_err(Clone::clone)?);
        }
        Ok(())
    });
    if let Some(out) = out {
        out.write(found);
    }
    result
}

/// Frees a view and everything that it lent. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_free(_: Option<Box<ViewHandle>>) {}

/// The authority of a view.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_authority(view: Option<&ViewHandle>) -> *const c_char {
    borrowed(view.map(|v| &v.authority))
}

/// The number of objects.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_count(view: Option<&ViewHandle>) -> usize {
    view.map_or(0, |v| v.observations.len())
}

/// The view as JSON, for the typed model of a binding.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_json(
    view: Option<&ViewHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    text_out(out, error, || {
        let view = view.ok_or_else(|| invalid("missing view"))?;
        serde_json::to_string(&ViewMessage::new(&view.view)).map_err(|error| encode(&error))
    })
}

/// An object by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_at(
    view: Option<&ViewHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    view.and_then(|v| v.observations.get(index))
}

/// The object or the part of a key, or NULL if the view does not have it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_get<'a>(
    view: Option<&'a ViewHandle>,
    key: Option<&KeyHandle>,
) -> Option<&'a ObservationHandle> {
    find(&view?.observations, &key?.key)
}

/// The observations are in the order of their keys. An object has its parts.
fn find<'v>(objects: &'v [ObservationHandle], key: &ObjectRef) -> Option<&'v ObservationHandle> {
    if let Some(parent) = &key.parent {
        let owner = find(objects, parent)?;
        let parts = owner.parts.iter().map(|(_, part)| part);
        let blocks = owner.blocks.iter().flat_map(|(_, blocks)| blocks);
        return parts.chain(blocks).find(|part| part.key.key == *key);
    }
    let at = |key: &ObjectRef| {
        objects
            .binary_search_by(|object| object.key.key.cmp(key))
            .ok()
    };
    // Settings such as `sys sshd` have no name or an empty name.
    let nameless = || {
        let mut other = key.clone();
        other.name = match key.name.as_deref() {
            None => Some(Box::default()),
            Some("") => None,
            Some(_) => return None,
        };
        at(&other)
    };
    objects.get(at(key).or_else(nameless)?)
}

/// The number of fields that two drivers give with different values: one
/// for each other driver of each field.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_difference_count(view: Option<&ViewHandle>) -> usize {
    view.map_or(0, |v| v.differences.len())
}

/// A difference by index, lent until the view is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_difference_at(
    view: Option<&ViewHandle>,
    index: usize,
) -> Option<&CDifference> {
    view.and_then(|v| v.differences.get(index)).map(|d| &d.view)
}

/// The driver that gave a field: the source of the observation, or another
/// driver of the device when the first does not give the field.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_observation_field_source(
    observation: Option<&ObservationHandle>,
    name: *const c_char,
) -> *const c_char {
    let Some(observation) = observation else {
        return std::ptr::null();
    };
    // SAFETY: the caller promises a readable string.
    let Ok(name) = (unsafe { text_in(name, "name") }) else {
        return std::ptr::null();
    };
    observation
        .sources
        .iter()
        .find(|(field, _)| field == name)
        .map_or(observation.source.as_ptr(), |(_, source)| source.as_ptr())
}

/// The key of an observation.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_key(
    observation: Option<&ObservationHandle>,
) -> Option<&KeyHandle> {
    observation.map(|o| &o.key)
}

/// The source of the facts, such as `rest`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_source(
    observation: Option<&ObservationHandle>,
) -> *const c_char {
    borrowed(observation.map(|o| &o.source))
}

/// 1 when the object exists, 0 when a read proved that it does not, and -1
/// when no source can tell.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_presence(observation: Option<&ObservationHandle>) -> i32 {
    match observation {
        Some(o) if o.present => 1,
        Some(o) if o.absent => 0,
        _ => -1,
    }
}

/// The revision of the object, if the source gives one.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_revision(
    observation: Option<&ObservationHandle>,
    revision: Out<'_, u64>,
) -> bool {
    let (Some(r), Some(out)) = (observation.and_then(|o| o.revision), revision) else {
        return false;
    };
    out.write(r);
    true
}

/// The number of fields.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_classification(
    observation: Option<&ObservationHandle>,
) -> CClassification {
    observation
        .and_then(|observation| observation.classification.as_ref())
        .map_or(
            CClassification {
                kind: ClassificationKind::Unknown,
                field: std::ptr::null(),
                source: std::ptr::null(),
                revision: 0,
                has_revision: false,
            },
            ClassificationHandle::lend,
        )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_field_count(observation: Option<&ObservationHandle>) -> usize {
    observation.map_or(0, |o| o.fields.len())
}

/// A field by index, in name order, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_field_at(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> Option<&CField> {
    observation
        .and_then(|o| o.fields.get(index))
        .map(|f| &f.view)
}

/// A field by its catalogue name, or NULL if the source did not give it.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_observation_field(
    observation: Option<&ObservationHandle>,
    name: *const c_char,
) -> Option<&CField> {
    // SAFETY: the caller promises a readable string.
    let name = unsafe { text_in(name, "name") }.ok()?;
    observation?
        .fields
        .iter()
        .find(|f| f.name.to_bytes() == name.as_bytes())
        .map(|f| &f.view)
}

/// The name of a field with nested blocks by index, in name order, or NULL after
/// the last.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_block_field_at(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> *const c_char {
    borrowed(
        observation
            .and_then(|o| o.blocks.get(index))
            .map(|(n, _)| n),
    )
}

/// A nested block of a field by index, in the order of the source, or NULL after
/// the last.
///
/// # Safety
/// The field is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_observation_block_at(
    observation: Option<&ObservationHandle>,
    field: *const c_char,
    index: usize,
) -> Option<&ObservationHandle> {
    // SAFETY: the caller promises a readable string.
    let field = unsafe { text_in(field, "field") }.ok()?;
    let mut blocks = observation?.blocks.iter();
    let (_, blocks) = blocks.find(|(name, _)| name.to_bytes() == field.as_bytes())?;
    blocks.get(index)
}

/// The number of parts, such as the members of a pool.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_count(observation: Option<&ObservationHandle>) -> usize {
    observation.map_or(0, |o| o.parts.len())
}

/// A part by index, in name order, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_at(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    observation.and_then(|o| o.parts.get(index)).map(|(_, p)| p)
}

/// The name of a part by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_name(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> *const c_char {
    borrowed(observation.and_then(|o| o.parts.get(index)).map(|(n, _)| n))
}
