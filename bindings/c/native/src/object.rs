// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock, PoisonError},
};

use bigip_control::{Kind, ObjectId};

use crate::ffi::Bytes;

#[derive(Default)]
#[repr(C)]
pub struct PlanObject {
    authority: Bytes,
    kind: Bytes,
    name: Bytes,
}

impl From<&ObjectId> for PlanObject {
    fn from(id: &ObjectId) -> Self {
        Self {
            authority: id.authority.as_bytes().into(),
            kind: catalogue_form(id.kind()).as_bytes().into(),
            name: id.name().as_bytes().into(),
        }
    }
}

/// The catalogue form of a kind, such as `ltm/pool`, which lives as long as
/// the process. A [`Bytes`] does not own its text, and the catalogue has a
/// bounded number of kinds, so each form is kept once.
fn catalogue_form(kind: &Kind) -> &'static str {
    static FORMS: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let path = kind.path();
    let mut forms = FORMS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(form) = forms.get(path.as_str()) {
        return form;
    }
    let form: &'static str = Box::leak(path.into_boxed_str());
    forms.insert(form);
    form
}
