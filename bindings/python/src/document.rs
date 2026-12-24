// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The classes of the documents of an engine, for
//! `bigip_control.document._documents.build`, and the native objects of a
//! document of the Declarative API.

use bigip_control::{application::declared::document_view, model::dynamic};
use bigip_control_generator::{
    Language, constant_name,
    documents::{Class, Document, Member, Native, Sort, plain},
};
use pyo3::{
    exceptions::{PyLookupError, PyValueError},
    prelude::*,
    types::{PyDict, PyList},
};

use crate::error::{core, raise};
use crate::key::PyKey;
use crate::view::{PyView, typed};

const PY: Language = Language::Python;

/// The classes of one engine, each after the class that it extends. For the
/// keys of a class, see `DocumentClass` in `_native.pyi`.
#[pyfunction]
pub(crate) fn document_module<'py>(py: Python<'py>, engine: &str) -> PyResult<Bound<'py, PyList>> {
    let document = Document::of(engine)
        .ok_or_else(|| PyLookupError::new_err(format!("no types for {engine}")))?;
    let classes = PyList::empty(py);
    for class in &document.classes {
        classes.append(described(py, &document, class)?)?;
    }
    Ok(classes)
}

fn described<'py>(
    py: Python<'py>,
    document: &Document,
    class: &Class,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("name", &class.name)?;
    out.set_item("id", &class.id)?;
    out.set_item("doc", class.doc())?;
    out.set_item("above", document.above(class).map(|above| &*above.id))?;
    let others = document.others(class).map(|sort| match sort {
        Sort::Object(_) => "objects",
        _ => "entries",
    });
    out.set_item("others", others)?;
    out.set_item(
        "native",
        match document.native(class) {
            Native::None => None,
            Native::Object => Some("object"),
            Native::View => Some("view"),
        },
    )?;
    let members = PyList::empty(py);
    for member in document.members(class) {
        members.append(property(py, &member)?)?;
    }
    out.set_item("members", members)?;
    Ok(out)
}

fn property<'py>(py: Python<'py>, member: &Member) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("name", member.name(PY))?;
    out.set_item("id", &member.id)?;
    out.set_item("doc", &member.doc)?;
    if let (Some(class), Some(words)) = (&member.words, member.sort.words()) {
        let words = words
            .iter()
            .map(|word| (constant_name(&plain(word)), *word));
        out.set_item("word_class", class)?;
        out.set_item("words", words.collect::<Vec<_>>())?;
    }
    Ok(out)
}

/// The view of a document of the Declarative API, and for each resource its key
/// or its error.
#[pyfunction]
pub(crate) fn declared_view<'py>(
    py: Python<'py>,
    document: &str,
) -> PyResult<(PyView, Vec<Bound<'py, PyAny>>)> {
    // The error of the parser can have a value of the document.
    let document = serde_json::from_str(document)
        .map_err(|_| PyValueError::new_err("the document is not JSON"))?;
    let found = core(py, document_view("", &document).map_err(Into::into))?;
    let objects = found.objects.into_iter().map(|object| match object {
        Ok(key) => Ok(PyKey(key).into_pyobject(py)?.into_any()),
        Err(problem) => Ok(raise(py, &problem.into())
            .into_value(py)
            .into_bound(py)
            .into_any()),
    });
    let objects = objects.collect::<PyResult<_>>()?;
    Ok((PyView(found.view), objects))
}

/// The object of a view with a path and one of some kinds.
#[pyfunction]
#[expect(clippy::needless_pass_by_value, reason = "a list arrives by value")]
pub(crate) fn view_named<'py>(
    py: Python<'py>,
    view: &PyView,
    kinds: Vec<String>,
    path: &str,
) -> PyResult<Bound<'py, PyAny>> {
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    typed(py, core(py, dynamic::named(&view.0, &kinds, path))?)
}
