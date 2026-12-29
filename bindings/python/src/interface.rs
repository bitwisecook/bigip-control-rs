// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of the generated classes, from the compiled catalogue, for
//! `bigip_control.model._kinds.build`.

use std::sync::OnceLock;

use bigip_control_generator::{
    Access, Field, Interface, Kind, Language, Module, Shape, constant_name,
};
use pyo3::{
    exceptions::PyRuntimeError,
    prelude::*,
    types::{PyDict, PyList},
};

const PY: Language = Language::Python;

fn interface() -> PyResult<&'static Interface> {
    static INTERFACE: OnceLock<Result<Interface, String>> = OnceLock::new();
    INTERFACE
        .get_or_init(|| Interface::built_for(PY).map_err(|conflict| conflict.to_string()))
        .as_ref()
        .map_err(|conflict| PyRuntimeError::new_err(conflict.clone()))
}

/// The digest of the compiled catalogue that the classes come from.
#[pyfunction]
pub(crate) fn interface_digest() -> PyResult<String> {
    Ok(interface()?.digest.clone())
}

/// The module and the name of the class of a kind, such as `ltm` and `Pool`.
#[pyfunction]
pub(crate) fn interface_class(kind: &str) -> PyResult<Option<(String, String)>> {
    let found = interface()?.kind(kind);
    Ok(found.map(|kind| {
        let module = bigip_control_generator::module_name(PY, &kind.module);
        (module, kind.class(PY))
    }))
}

/// The kinds of one module: for each, `(class, kind, access, doc, links, fields)`,
/// where `links` is the name of the class with every link of the kind. For the
/// keys of a field, see `Field` in `_native.pyi`.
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
            let part = field
                .shape()
                .is_nested()
                .then(|| field.to.first().and_then(|id| interface.kind(id)));
            if matches!(part, Some(None)) {
                continue;
            }
            fields.append(described(py, found, kind, field, part.flatten())?)?;
        }
        kinds.append((
            kind.class(PY),
            &*kind.id,
            kind.access.as_str(),
            kind.doc(),
            found.links_class(PY, kind),
            fields,
        ))?;
    }
    Ok(kinds)
}

fn described<'py>(
    py: Python<'py>,
    module: &Module,
    kind: &Kind,
    field: &Field,
    part: Option<&Kind>,
) -> PyResult<Bound<'py, PyDict>> {
    let shape = field.shape();
    let out = PyDict::new(py);
    out.set_item("name", field.name(PY))?;
    out.set_item("id", &*field.id)?;
    out.set_item("shape", shape.as_str())?;
    out.set_item("doc", field.doc())?;
    if field.editable() {
        out.set_item("clear", field.clear_name(PY))?;
    }
    if let Some(part) = part {
        out.set_item("part", &*part.id)?;
        out.set_item("managed", part.access == Access::Manage)?;
    } else if !field.to.is_empty() {
        let to = field.to.iter().map(|kind| &**kind);
        out.set_item("to", to.collect::<Vec<_>>())?;
    }
    if let Some(filter) = &field.filter {
        out.set_item("filter", &**filter)?;
    }
    if let Some(through) = &field.through {
        out.set_item("through", &**through)?;
    }
    if let Shape::Switch(on, off) = shape {
        out.set_item("switch", (on, off))?;
    }
    if let Shape::List(item) = shape {
        out.set_item("items", item.as_str())?;
    }
    if let Some(class) = module.words_class(PY, kind, field) {
        out.set_item("word_class", class)?;
        out.set_item("closed", field.words.closed)?;
        let words = field.words.known.iter();
        let words = words.map(|word| (constant_name(word), &**word));
        out.set_item("words", words.collect::<Vec<_>>())?;
    }
    Ok(out)
}
