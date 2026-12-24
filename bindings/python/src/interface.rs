// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of the generated classes, from the compiled catalogue, for
//! `bigip_control.model._kinds.build`.

use std::sync::OnceLock;

use bigip_control_generator::{Access, Form, Interface, Kind, Language};
use pyo3::{exceptions::PyRuntimeError, prelude::*, types::PyList};

const PY: Language = Language::Python;

fn interface() -> PyResult<&'static Interface> {
    static INTERFACE: OnceLock<Result<Interface, String>> = OnceLock::new();
    INTERFACE
        .get_or_init(|| Interface::built_for(PY).map_err(|conflict| conflict.to_string()))
        .as_ref()
        .map_err(|conflict| PyRuntimeError::new_err(conflict.clone()))
}

fn class_path(kind: &Kind, suffix: &str) -> String {
    format!(
        "bigip_control.model.{}.{}{suffix}",
        bigip_control_generator::module_name(PY, &kind.module),
        kind.class(PY)
    )
}

/// The digest of the compiled catalogue that the classes come from.
#[pyfunction]
pub(crate) fn interface_digest() -> PyResult<String> {
    Ok(interface()?.digest.clone())
}

/// The kinds of one module: for each, `(class, kind, access, doc, fields)`.
/// A field is `(name, id, form, part, part_edit, editable, clear, doc, to)`,
/// where `part` and `part_edit` are the full names of the classes of a part
/// kind, and `to` has the kinds that a link can name.
#[pyfunction]
pub(crate) fn interface_module<'py>(py: Python<'py>, module: &str) -> PyResult<Bound<'py, PyList>> {
    let interface = interface()?;
    let Some(found) = interface.module(module) else {
        return Err(pyo3::exceptions::PyLookupError::new_err(format!(
            "the catalogue has no module {module}"
        )));
    };
    let kinds = PyList::empty(py);
    for kind in &found.kinds {
        let fields = PyList::empty(py);
        for field in &kind.fields {
            let part = (field.form == Form::Parts)
                .then(|| field.to.first().and_then(|id| interface.kind(id)))
                .flatten();
            if field.form == Form::Parts && part.is_none() {
                continue;
            }
            let part_edit = part
                .filter(|p| p.access == Access::Manage)
                .map(|p| class_path(p, "Edit"));
            fields.append((
                field.name(PY),
                &*field.id,
                field.form.as_str(),
                part.map(|p| class_path(p, "")),
                part_edit,
                field.editable(),
                field.clear_name(PY),
                field.doc(),
                field.to.iter().map(|kind| &**kind).collect::<Vec<_>>(),
            ))?;
        }
        kinds.append((
            kind.class(PY),
            &*kind.id,
            kind.access.as_str(),
            kind.doc(),
            fields,
        ))?;
    }
    Ok(kinds)
}
