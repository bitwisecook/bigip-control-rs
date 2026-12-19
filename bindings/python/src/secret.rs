// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Secrets: the resolver of the program and the token of a field.

use bigip_control::secret::{
    ResolverError, SecretLookup, SecretResolver, SecretToken as CoreToken, SecretValue,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::call::call_program;

/// A resolver of the program, called with the interpreter lock.
pub(crate) struct PyResolver(pub(crate) Py<PyAny>);

impl SecretResolver for PyResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        Python::attach(|py| {
            // The error of the program can repeat a part of the answer of its
            // store, so it is not kept.
            let failed =
                |_: PyErr| -> ResolverError { "the resolver of the program raised".into() };
            let secret = py.import("bigip_control.secret").map_err(failed)?;
            let settings = PyDict::new(py);
            for (name, value) in &lookup.settings {
                settings.set_item(name, value).map_err(failed)?;
            }
            let kwargs = PyDict::new(py);
            kwargs.set_item("source", &lookup.source).map_err(failed)?;
            kwargs
                .set_item("version", &lookup.version)
                .map_err(failed)?;
            kwargs.set_item("kind", &lookup.kind).map_err(failed)?;
            kwargs.set_item("settings", settings).map_err(failed)?;
            kwargs
                .set_item("application", &lookup.application)
                .map_err(failed)?;
            let lookup = secret
                .getattr("SecretLookup")
                .and_then(|class| class.call((&lookup.location,), Some(&kwargs)))
                .map_err(failed)?;
            let resolver = self.0.bind(py);
            let function = resolver
                .getattr("resolve")
                .unwrap_or_else(|_| resolver.clone());
            let found = call_program(&function, &[lookup], false).map_err(failed)?;
            if found.is_none() {
                return Ok(None);
            }
            let value = secret.getattr("SecretValue").map_err(failed)?;
            let found = if found.is_instance(&value).map_err(failed)? {
                found
            } else {
                value.call1((found,)).map_err(failed)?
            };
            let bytes: Vec<u8> = found
                .call_method0("reveal_bytes")
                .and_then(|b| b.extract())
                .map_err(failed)?;
            found.call_method0("clear").map_err(failed)?;
            Ok(Some(bytes.into()))
        })
    }
}

/// The token of a Python `SecretToken`.
pub(crate) fn token_of(token: &Bound<'_, PyAny>) -> PyResult<CoreToken> {
    let class = token
        .py()
        .import("bigip_control.secret")?
        .getattr("SecretToken")?;
    if !token.is_instance(&class)? {
        return Err(PyTypeError::new_err(format!(
            "a secret field takes a SecretToken, not {}",
            token.get_type().name()?
        )));
    }
    let secret: String = token.getattr("secret")?.extract()?;
    let source: Option<String> = token.getattr("source")?.extract()?;
    let version: Option<String> = token.getattr("version")?.extract()?;
    let invalid = |e: bigip_control::secret::FormatError| PyValueError::new_err(e.to_string());
    let core = match source {
        Some(source) => CoreToken::at(source, secret).map_err(invalid)?,
        None => CoreToken::new(secret).map_err(invalid)?,
    };
    match version {
        Some(version) => core.with_version(version).map_err(invalid),
        None => Ok(core),
    }
}
