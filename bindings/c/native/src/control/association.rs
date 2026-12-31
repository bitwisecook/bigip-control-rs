// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::ffi::{CString, c_char, c_void};

use bigip_control::{
    Call, Class, ObjectId, Problem,
    application::association::{
        Association, Coverage, Lookup, Match, Observation, Report, Resolver, WorkloadId,
    },
};

use crate::ffi::{Out, array, write_view};

use super::{
    call::{CallHandle, with_call_budget},
    error::{ErrorOut, Outcome, borrowed, invalid, status, text},
    estate::EstateHandle,
    key::{KeyHandle, key_of},
    value::text_in,
};

#[repr(C)]
pub struct WorkloadView {
    provider: *const c_char,
    name: *const c_char,
}

#[repr(C)]
pub struct ObjectView {
    authority: *const c_char,
    key: *const KeyHandle,
}

#[repr(C)]
pub struct LookupView {
    by: u32,
    workload: WorkloadView,
    object: ObjectView,
}

#[repr(C)]
pub struct AssociationView {
    workload: WorkloadView,
    object: ObjectView,
    ambiguity: *const c_char,
}

#[repr(C)]
pub struct EvidenceView {
    source: *const c_char,
    revision: *const c_char,
    partial_reason: *const c_char,
}

unsafe fn optional_text(value: *const c_char, label: &str) -> Outcome<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    // SAFETY: the C caller supplies a readable string for a non-null field.
    unsafe { text_in(value, label) }.map(|value| Some(value.to_owned()))
}

impl WorkloadView {
    unsafe fn read(&self) -> Outcome<WorkloadId> {
        // SAFETY: the C caller supplies readable strings for these fields.
        unsafe {
            Ok(WorkloadId::new(
                text_in(self.provider, "workload provider")?,
                text_in(self.name, "workload name")?,
            ))
        }
    }
}

impl ObjectView {
    unsafe fn read(&self) -> Outcome<ObjectId> {
        // SAFETY: the C caller supplies a readable string for the authority.
        let authority = unsafe { text_in(self.authority, "object authority") }?.to_owned();
        Ok(ObjectId {
            authority,
            // SAFETY: a non-null selected key is live for this call.
            object: key_of(unsafe { self.key.as_ref() })?.clone(),
        })
    }
}

impl LookupView {
    unsafe fn read(&self) -> Outcome<Lookup> {
        // SAFETY: only the selected case is read, and the caller supplies its fields.
        unsafe {
            match self.by {
                1 => self.workload.read().map(Lookup::Workload),
                2 => self.object.read().map(Lookup::Object),
                _ => Err(invalid("unknown workload association lookup kind")),
            }
        }
    }
}

struct WorkloadText {
    provider: CString,
    name: CString,
}

impl From<&WorkloadId> for WorkloadText {
    fn from(id: &WorkloadId) -> Self {
        Self {
            provider: text(&id.provider),
            name: text(&id.name),
        }
    }
}

impl WorkloadText {
    fn view(&self) -> WorkloadView {
        WorkloadView {
            provider: self.provider.as_ptr(),
            name: self.name.as_ptr(),
        }
    }
}

struct ObjectKey {
    authority: CString,
    key: KeyHandle,
}

impl From<&ObjectId> for ObjectKey {
    fn from(id: &ObjectId) -> Self {
        Self {
            authority: text(&id.authority),
            key: KeyHandle::new(id.object.clone()),
        }
    }
}

impl ObjectKey {
    fn view(&self) -> ObjectView {
        ObjectView {
            authority: self.authority.as_ptr(),
            key: &raw const self.key,
        }
    }
}

enum Query {
    Workload(WorkloadText),
    Object(ObjectKey),
}

impl From<&Lookup> for Query {
    fn from(lookup: &Lookup) -> Self {
        match lookup {
            Lookup::Workload(id) => Self::Workload(id.into()),
            Lookup::Object(id) => Self::Object(id.into()),
        }
    }
}

impl Query {
    fn view(&self) -> LookupView {
        match self {
            Self::Workload(workload) => LookupView {
                by: 1,
                workload: workload.view(),
                object: ObjectView {
                    authority: std::ptr::null(),
                    key: std::ptr::null(),
                },
            },
            Self::Object(object) => LookupView {
                by: 2,
                workload: WorkloadView {
                    provider: std::ptr::null(),
                    name: std::ptr::null(),
                },
                object: object.view(),
            },
        }
    }
}

struct Entry {
    workload: WorkloadText,
    object: ObjectKey,
    ambiguity: Option<CString>,
}

impl From<&Association> for Entry {
    fn from(association: &Association) -> Self {
        Self {
            workload: (&association.workload).into(),
            object: (&association.object).into(),
            ambiguity: match &association.interpretation {
                Match::Matched => None,
                Match::Ambiguous { reason } => Some(text(reason)),
            },
        }
    }
}

impl Entry {
    fn view(&self) -> AssociationView {
        AssociationView {
            workload: self.workload.view(),
            object: self.object.view(),
            ambiguity: borrowed(self.ambiguity.as_ref()),
        }
    }
}

struct Source {
    id: CString,
    revision: Option<CString>,
    partial_reason: Option<CString>,
    entries: Vec<Entry>,
}

impl Source {
    fn view(&self) -> EvidenceView {
        EvidenceView {
            source: self.id.as_ptr(),
            revision: borrowed(self.revision.as_ref()),
            partial_reason: borrowed(self.partial_reason.as_ref()),
        }
    }
}

pub struct AssociationReport {
    query: Query,
    sources: Vec<Source>,
}

impl AssociationReport {
    fn copy(call: &Call, report: &Report) -> Outcome<Self> {
        let sources = report
            .observations()
            .iter()
            .map(|observation| {
                call.check()?;
                let entries = observation
                    .associations
                    .iter()
                    .map(|association| {
                        call.check()?;
                        Ok(Entry::from(association))
                    })
                    .collect::<Outcome<_>>()?;
                Ok(Source {
                    id: text(&observation.source),
                    revision: observation.revision.as_deref().map(text),
                    partial_reason: match &observation.coverage {
                        Coverage::Complete => None,
                        Coverage::Partial { reason } => Some(text(reason)),
                    },
                    entries,
                })
            })
            .collect::<Outcome<_>>()?;
        call.check()?;
        Ok(Self {
            query: report.lookup().into(),
            sources,
        })
    }
}

pub struct Answer<'a> {
    call: &'a Call,
    observations: Outcome<Vec<Observation>>,
}

type Observe = for<'b> unsafe extern "C" fn(*mut c_void, &LookupView, &mut Answer<'b>) -> bool;

#[repr(C)]
pub struct Callbacks {
    context: *mut c_void,
    observe: Option<Observe>,
}

struct Provider {
    context: *mut c_void,
    observe: Observe,
}

// SAFETY: blocking Estate calls the provider once, synchronously on the calling thread.
// It never stores the provider or sends it to a worker. Foreign code keeps the context alive.
unsafe impl Send for Provider {}
// SAFETY: the provider is local to one synchronous call, as for Send.
unsafe impl Sync for Provider {}

impl Resolver for Provider {
    fn observe(&self, call: &Call, lookup: &Lookup) -> Result<Vec<Observation>, Problem> {
        let mut answer = Answer {
            call,
            observations: Ok(Vec::new()),
        };
        let query = Query::from(lookup);
        // SAFETY: all arguments live during the callback and foreign code may not retain them.
        let completed = unsafe { (self.observe)(self.context, &query.view(), &mut answer) };
        let observations = answer
            .observations
            .map_err(|error| error.problem().clone())?;
        if completed {
            Ok(observations)
        } else {
            Err(Problem::new(
                Class::Invalid,
                "bigip.observation.invalid",
                "the workload association resolver did not finish its answer",
            ))
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_answer_active(answer: Option<&Answer<'_>>) -> bool {
    answer.is_some_and(|answer| answer.observations.is_ok() && answer.call.check().is_ok())
}

/// # Safety
/// The evidence, entries and their nested fields must be readable during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_association_answer_add(
    answer: Option<&mut Answer<'_>>,
    evidence: Option<&EvidenceView>,
    entries: *const AssociationView,
    count: usize,
) -> bool {
    let Some(answer) = answer else { return false };
    let Ok(observations) = &mut answer.observations else {
        return false;
    };
    let read = || -> Outcome<Observation> {
        answer.call.check()?;
        let evidence = evidence.ok_or_else(|| invalid("missing association source"))?;
        // SAFETY: the C caller supplies the source and count readable entries and fields.
        unsafe {
            let entries = array(entries, count, "invalid associations")
                .map_err(|error| invalid(error.to_string()))?;
            let associations = entries
                .iter()
                .map(|entry| {
                    answer.call.check()?;
                    Ok(Association {
                        workload: entry.workload.read()?,
                        object: entry.object.read()?,
                        interpretation: optional_text(entry.ambiguity, "ambiguity reason")?
                            .map_or(Match::Matched, |reason| Match::Ambiguous { reason }),
                    })
                })
                .collect::<Outcome<_>>()?;
            Ok(Observation {
                source: text_in(evidence.source, "source")?.to_owned(),
                revision: optional_text(evidence.revision, "source revision")?,
                coverage: optional_text(evidence.partial_reason, "partial coverage reason")?
                    .map_or(Coverage::Complete, |reason| Coverage::Partial { reason }),
                associations,
            })
        }
    };
    match read() {
        Ok(source) => {
            observations.push(source);
            true
        }
        Err(error) => {
            answer.observations = Err(error);
            false
        }
    }
}

/// # Safety
/// The lookup fields and callback context must live throughout this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_workload_associations(
    estate: Option<&EstateHandle>,
    lookup: Option<&LookupView>,
    resolver: Option<&Callbacks>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<AssociationReport>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let estate = estate.ok_or_else(|| invalid("missing estate"))?;
        let lookup = lookup.ok_or_else(|| invalid("missing association lookup"))?;
        let resolver = resolver.ok_or_else(|| invalid("missing association resolver"))?;
        let provider = Provider {
            context: resolver.context,
            observe: resolver
                .observe
                .ok_or_else(|| invalid("missing association callback"))?,
        };
        with_call_budget(call, "estate", |budget| {
            // SAFETY: the caller supplies readable lookup fields.
            let lookup = unsafe { lookup.read()? };
            let report = estate
                .estate()
                .workload_associations(budget, lookup, &provider)?;
            AssociationReport::copy(budget, &report)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_report_lookup(
    report: Option<&AssociationReport>,
    out: Out<'_, LookupView>,
) -> bool {
    write_view(out, report.map(|report| report.query.view()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_report_count(report: Option<&AssociationReport>) -> usize {
    report.map_or(0, |report| report.sources.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_report_source_at(
    report: Option<&AssociationReport>,
    index: usize,
    out: Out<'_, EvidenceView>,
    count: Out<'_, usize>,
) -> bool {
    let source = report.and_then(|report| report.sources.get(index));
    if let Some(count) = count {
        count.write(source.map_or(0, |source| source.entries.len()));
    }
    write_view(out, source.map(Source::view))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_report_association_at(
    report: Option<&AssociationReport>,
    source: usize,
    index: usize,
    out: Out<'_, AssociationView>,
) -> bool {
    write_view(
        out,
        report
            .and_then(|report| report.sources.get(source)?.entries.get(index))
            .map(Entry::view),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_association_report_free(_: Option<Box<AssociationReport>>) {}
