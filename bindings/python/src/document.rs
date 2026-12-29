// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The classes of the documents of an engine, for
//! `bigip_control.document._documents.build`, and the native objects of a
//! document of the Declarative API.

use bigip_control::model::{dynamic, native_objects};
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
            Native::None => vec![],
            Native::Object(_) => vec!["object"],
            Native::Objects(Some(_)) => vec!["object", "native_objects"],
            Native::Objects(None) => vec!["native_objects"],
            Native::View => vec!["view"],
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

/// The view of the native objects that a document sets. For each block that has
/// one, it also has the key of each object, or its error.
#[pyfunction]
pub(crate) fn document_natives<'py>(
    py: Python<'py>,
    engine: &str,
    document: &str,
) -> PyResult<(PyView, Bound<'py, PyDict>)> {
    // The error of the parser can have a value of the document.
    let document = serde_json::from_str(document)
        .map_err(|_| PyValueError::new_err("the document is not JSON"))?;
    let found = core(
        py,
        native_objects(engine, "", &document, None).map_err(Into::into),
    )?
    .ok_or_else(|| PyLookupError::new_err(format!("no native objects for {engine}")))?;
    let blocks = PyDict::new(py);
    for (block, own) in found.blocks {
        let own = own.into_iter().map(|object| match object {
            Ok(key) => Ok(PyKey(key).into_pyobject(py)?.into_any()),
            Err(problem) => Ok(raise(py, &problem.into())
                .into_value(py)
                .into_bound(py)
                .into_any()),
        });
        blocks.set_item(block, own.collect::<PyResult<Vec<_>>>()?)?;
    }
    Ok((PyView(found.view), blocks))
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
