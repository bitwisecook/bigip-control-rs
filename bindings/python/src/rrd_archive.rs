// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pull a bounded snapshot from a trusted Python provider on the native SDK path.

use std::{io::Write, num::NonZeroUsize};

use bigip_control::files::Digest;
use bigip_control::stats::rrd::{
    Dataset,
    archive::{Archive, Consistency, Origin, Provider, Receipt, Request},
};
use bigip_control::{Call, Class, Delivery, DeviceIdentity, Problem};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};

use crate::call::call_program;

const MODULE: &str = "bigip_control.profile.rrd_archive";
const CHUNK_BYTES: usize = 64 * 1024;

pub(crate) struct PythonProvider(pub(crate) Py<PyAny>);

pub(crate) fn arguments(
    expected: &Bound<'_, PyAny>,
    request: &Bound<'_, PyAny>,
) -> PyResult<(Origin, Request)> {
    let origin = extract_origin(expected)?;
    let dataset = extract_dataset(&request.getattr("dataset")?)?;
    let max_bytes = NonZeroUsize::new(request.getattr("max_bytes")?.extract()?)
        .ok_or_else(|| PyValueError::new_err("max_bytes must be positive"))?;
    Ok((origin, Request { dataset, max_bytes }))
}

impl Provider for PythonProvider {
    fn origin(&self, call: &Call) -> Result<Origin, Problem> {
        call.check()?;
        Python::attach(|py| {
            let origin = self.0.bind(py).getattr("origin").map_err(|_| failed())?;
            let observed = call_program(&origin, &[], false).map_err(|_| failed())?;
            extract_origin(&observed).map_err(|_| failed())
        })
    }

    fn copy(
        &self,
        call: &Call,
        expected: &Origin,
        request: Request,
        output: &mut dyn Write,
    ) -> Result<Receipt, Problem> {
        Python::attach(|py| {
            let types = py.import(MODULE).map_err(|_| failed())?;
            let expected = origin_value(&types, expected).map_err(|_| failed())?;
            let dataset = dataset_value(&types, request.dataset).map_err(|_| failed())?;
            let ceiling = request.max_bytes.get();
            let request = types
                .call_method1("RRDArchiveRequest", (dataset, ceiling))
                .map_err(|_| failed())?;
            let open = self.0.bind(py).getattr("open").map_err(|_| failed())?;
            call.check()?;
            let stream = call_program(&open, &[expected, request], false).map_err(|_| failed())?;

            let receipt = copy_stream(call, &stream, ceiling, output);
            // Once open has returned, always release the stream on this callback context.
            // Retain the first failure if cleanup also fails.
            let closed = stream
                .getattr("close")
                .and_then(|close| call_program(&close, &[], false))
                .map_err(|_| failed());
            receipt.and_then(|receipt| closed.map(|_| receipt))
        })
    }
}

fn copy_stream(
    call: &Call,
    stream: &Bound<'_, PyAny>,
    mut remaining: usize,
    output: &mut dyn Write,
) -> Result<Receipt, Problem> {
    let read = stream.getattr("read").map_err(|_| failed())?;
    loop {
        call.check()?;
        // Ask for one sentinel byte at the ceiling to distinguish EOF from truncation.
        let limit = remaining.clamp(1, CHUNK_BYTES);
        let limit_arg = limit
            .into_pyobject(stream.py())
            .expect("usize conversion is infallible")
            .into_any();
        let chunk = call_program(&read, &[limit_arg], false).map_err(|_| failed())?;
        call.check()?;
        let bytes = chunk.cast::<PyBytes>().map_err(|_| failed())?.as_bytes();
        if bytes.is_empty() {
            break;
        }
        if bytes.len() > remaining {
            return Err(Problem::new(
                Class::Exhausted,
                "bigip.rrd.archive-size",
                "the RRD snapshot exceeds the selected byte limit",
            )
            .delivered(Delivery::Answered));
        }
        if bytes.len() > limit {
            return Err(failed());
        }
        output.write_all(bytes).map_err(|_| failed())?;
        remaining -= bytes.len();
    }
    call.check()?;
    let receipt = stream.getattr("receipt").map_err(|_| failed())?;
    let evidence = call_program(&receipt, &[], false).map_err(|_| failed())?;
    extract_receipt(&evidence).map_err(|_| {
        Problem::new(
            Class::Integrity,
            "bigip.rrd.archive-receipt",
            "the RRD provider returned malformed snapshot evidence",
        )
        .delivered(Delivery::Answered)
    })
}

fn failed() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.rrd.archive-provider",
        "the RRD snapshot provider did not return complete evidence",
    )
}

fn extract_origin(value: &Bound<'_, PyAny>) -> PyResult<Origin> {
    let device = value.getattr("device")?;
    Ok(Origin {
        authority: value.getattr("authority")?.extract()?,
        device: DeviceIdentity {
            member: device.getattr("member")?.extract()?,
            version: device.getattr("version")?.extract()?,
            build: device.getattr("build")?.extract()?,
        },
        boot_id: value.getattr("boot_id")?.extract()?,
    })
}

fn extract_dataset(value: &Bound<'_, PyAny>) -> PyResult<Dataset> {
    match value.extract::<String>()?.as_str() {
        "cpu" => Ok(Dataset::Cpu),
        "memory" => Ok(Dataset::Memory),
        "throughput" => Ok(Dataset::Throughput),
        "connections" => Ok(Dataset::Connections),
        _ => Err(PyValueError::new_err("unknown RRD dataset")),
    }
}

fn extract_receipt(value: &Bound<'_, PyAny>) -> PyResult<Receipt> {
    let consistency = match value.getattr("consistency")?.extract::<String>()?.as_str() {
        "immutable-snapshot" => Consistency::ImmutableSnapshot,
        "coordinated-read" => Consistency::CoordinatedRead,
        "unverified" => Consistency::Unverified,
        _ => return Err(PyValueError::new_err("unknown RRD snapshot consistency")),
    };
    let digest = value.getattr("sha256")?.extract::<String>()?;
    Ok(Receipt {
        origin: extract_origin(&value.getattr("origin")?)?,
        dataset: extract_dataset(&value.getattr("dataset")?)?,
        consistency,
        length: value.getattr("length")?.extract()?,
        digest: Digest::from_hex(&digest)
            .map_err(|_| PyValueError::new_err("invalid RRD SHA-256 digest"))?,
    })
}

fn origin_value<'py>(types: &Bound<'py, PyModule>, origin: &Origin) -> PyResult<Bound<'py, PyAny>> {
    let device = &origin.device;
    let identity =
        types
            .getattr("DeviceIdentity")?
            .call1((&device.member, &device.version, &device.build))?;
    types.call_method1(
        "RRDArchiveOrigin",
        (&origin.authority, identity, &origin.boot_id),
    )
}

fn dataset_value<'py>(
    types: &Bound<'py, PyModule>,
    dataset: Dataset,
) -> PyResult<Bound<'py, PyAny>> {
    let name = match dataset {
        Dataset::Cpu => "cpu",
        Dataset::Memory => "memory",
        Dataset::Throughput => "throughput",
        Dataset::Connections => "connections",
    };
    types.call_method1("RRDDataset", (name,))
}

pub(crate) fn result(py: Python<'_>, archive: &Archive) -> PyResult<Py<PyAny>> {
    let types = py.import(MODULE)?;
    let receipt = archive.receipt();
    let consistency = match receipt.consistency {
        Consistency::ImmutableSnapshot => "immutable-snapshot",
        Consistency::CoordinatedRead => "coordinated-read",
        Consistency::Unverified => "unverified",
    };
    let evidence = types.call_method1(
        "RRDArchiveReceipt",
        (
            origin_value(&types, &receipt.origin)?,
            dataset_value(&types, receipt.dataset)?,
            types.call_method1("RRDConsistency", (consistency,))?,
            receipt.length,
            receipt.digest.as_str(),
        ),
    )?;
    Ok(types
        .call_method1("RRDArchive", (evidence, PyBytes::new(py, archive.bytes())))?
        .unbind())
}
