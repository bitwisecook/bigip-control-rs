// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Verified archive streaming to caller-owned binary staging.

use std::{
    io::{self, Write},
    time::Duration,
};

use bigip_control::{
    Call, DeviceIdentity,
    blocking::Device,
    files::{Area, Digest, EncryptedUcsReceipt, FileName, artefact::ArtefactRef},
};
use pyo3::{
    exceptions::{PyOSError, PyTypeError, PyValueError},
    prelude::*,
    types::PyBytes,
};

use crate::{call::call_program, error::core};

/// An acknowledged archive and the physical member that supplied it.
#[pyclass(frozen, module = "bigip_control._native", name = "EncryptedUCSRequest")]
#[derive(Clone)]
pub(crate) struct Request {
    expected: DeviceIdentity,
    name: FileName,
    size: u64,
    digest: Digest,
}

#[pymethods]
impl Request {
    #[new]
    #[pyo3(signature = (*, member, version, build, name, size, sha256))]
    fn new(
        py: Python<'_>,
        member: String,
        version: String,
        build: String,
        name: &str,
        size: u64,
        sha256: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            expected: DeviceIdentity {
                member,
                version,
                build,
            },
            name: core(py, FileName::new(name).map_err(Into::into))?,
            size,
            digest: core(py, Digest::from_hex(sha256).map_err(Into::into))?,
        })
    }
}

/// The physical member and verified bytes delivered into staging.
#[pyclass(frozen, module = "bigip_control._native", name = "EncryptedUCSReceipt")]
pub(crate) struct Receipt(EncryptedUcsReceipt);

#[pymethods]
impl Receipt {
    #[getter]
    fn member(&self) -> &str {
        &self.0.device.member
    }

    #[getter]
    fn version(&self) -> &str {
        &self.0.device.version
    }

    #[getter]
    fn build(&self) -> &str {
        &self.0.device.build
    }

    #[getter]
    fn size(&self) -> u64 {
        self.0.size
    }

    #[getter]
    fn sha256(&self) -> &str {
        self.0.digest.as_str()
    }
}

pub(crate) fn transfer_call(timeout: Option<f64>) -> PyResult<Call> {
    let call = Call::new();
    let Some(seconds) = timeout else {
        return Ok(call);
    };
    let limit = Duration::try_from_secs_f64(seconds).map_err(|_| {
        PyValueError::new_err("timeout must be a finite nonnegative number of seconds")
    })?;
    Ok(call.capped_within(limit))
}

/// Keeps the original writer exception out of the transport error and logs.
pub(crate) struct Staging {
    write: Py<PyAny>,
    flush: Py<PyAny>,
    error: Option<PyErr>,
}

impl Staging {
    pub(crate) fn new(writer: &Bound<'_, PyAny>) -> PyResult<Self> {
        let write = writer.getattr("write")?;
        let flush = writer.getattr("flush")?;
        if !write.is_callable() || !flush.is_callable() {
            return Err(PyTypeError::new_err(
                "staging requires callable write and flush methods",
            ));
        }
        Ok(Self {
            write: write.unbind(),
            flush: flush.unbind(),
            error: None,
        })
    }

    fn result<T>(&mut self, result: PyResult<T>) -> io::Result<T> {
        result.map_err(|error| {
            self.error = Some(error);
            io::Error::other("Python UCS staging callback failed")
        })
    }

    pub(crate) fn download(
        mut self,
        device: &Device,
        call: &Call,
        request: &Request,
        max_bytes: u64,
    ) -> PyResult<Receipt> {
        let result = (|| {
            call.check()?;
            let transfer = device.files(call)?;
            let reference = ArtefactRef {
                file: transfer.file(&Area::new("ucs"), &request.name)?,
                size: request.size,
                digest: request.digest.clone(),
                warnings: Vec::new(),
                unencrypted_export: false,
            };
            Ok(transfer.download_encrypted_ucs_to(
                call,
                &request.expected,
                &reference,
                max_bytes,
                &mut self,
            )?)
        })();
        if let Some(error) = self.error {
            return Err(error);
        }
        Python::attach(|py| core(py, result)).map(Receipt)
    }
}

impl Write for Staging {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        let result = Python::attach(|py| {
            let count = call_program(
                self.write.bind(py),
                &[PyBytes::new(py, part).into_any()],
                false,
            )?
            .extract::<usize>()?;
            if count != part.len() {
                return Err(PyOSError::new_err(
                    "the UCS staging writer did not write the entire part",
                ));
            }
            Ok(count)
        });
        self.result(result)
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = Python::attach(|py| call_program(self.flush.bind(py), &[], false).map(drop));
        self.result(result)
    }
}
