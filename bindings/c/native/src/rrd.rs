// SPDX-License-Identifier: MIT

use std::time::UNIX_EPOCH;

use bigip_control::{
    profile::Counter,
    stats::rrd::{Dataset, Query, Row, Sample},
};
use bigip_control_protocol::adaptor::session::Session;
use bigip_control_protocol::driver::rest::sample_rrd_history;

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, RawError, argument},
    },
    ffi::{Bytes, Out, write_view},
    profile::{OptionalCounter, ReadDevice},
};

#[repr(C)]
pub struct RrdQuery {
    dataset: u32,
    start: u64,
    end: u64,
    resolution: u32,
}

pub(crate) const fn dataset_of(value: u32) -> Option<Dataset> {
    match value {
        0 => Some(Dataset::Cpu),
        1 => Some(Dataset::Memory),
        2 => Some(Dataset::Throughput),
        3 => Some(Dataset::Connections),
        _ => None,
    }
}

pub(crate) const fn dataset_id(dataset: Dataset) -> u32 {
    match dataset {
        Dataset::Cpu => 0,
        Dataset::Memory => 1,
        Dataset::Throughput => 2,
        Dataset::Connections => 3,
    }
}

impl TryFrom<&RrdQuery> for Query {
    type Error = RawError;

    fn try_from(raw: &RrdQuery) -> Result<Self, Self::Error> {
        let dataset = dataset_of(raw.dataset).ok_or_else(|| argument("unknown RRD dataset"))?;
        Query::new(dataset, raw.start, raw.end, raw.resolution)
            .map_err(|problem| RawError::Core(problem.into()))
    }
}

impl From<Query> for RrdQuery {
    fn from(query: Query) -> Self {
        Self {
            dataset: dataset_id(query.dataset()),
            start: query.start(),
            end: query.end(),
            resolution: query.resolution(),
        }
    }
}

#[repr(C)]
pub struct RrdInfo {
    device: ReadDevice,
    query: RrdQuery,
    read_started_at_ms: u64,
    columns: [Bytes; 2],
    observed_step_seconds: OptionalCounter,
    count: usize,
}

impl From<&Sample> for RrdInfo {
    fn from(sample: &Sample) -> Self {
        let history = &sample.history;
        Self {
            device: (&sample.device).into(),
            query: history.query.into(),
            read_started_at_ms: sample
                .read_started_at
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|time| u64::try_from(time.as_millis()).ok())
                .unwrap_or_default(),
            columns: history.columns.map(|name| name.as_bytes().into()),
            observed_step_seconds: history.observed_step_seconds.map(Counter).into(),
            count: history.rows.len(),
        }
    }
}

#[repr(C)]
struct OptionalNumber {
    value: f64,
    present: bool,
}

impl From<Option<f64>> for OptionalNumber {
    fn from(value: Option<f64>) -> Self {
        Self {
            value: value.unwrap_or_default(),
            present: value.is_some(),
        }
    }
}

#[repr(C)]
pub struct RrdRow {
    unix_seconds: u64,
    values: [OptionalNumber; 2],
}

impl From<&Row> for RrdRow {
    fn from(row: &Row) -> Self {
        Self {
            unix_seconds: row.unix_seconds,
            values: row.values.map(OptionalNumber::from),
        }
    }
}

/// Reads a bounded RRD history window over a REST connection.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_rrd_history(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    query: Option<&RrdQuery>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Sample>>>,
    error: ErrorOut<'_>,
) -> u32 {
    On {
        driver,
        providers,
        call,
    }
    .read(out, error, || {
        let query = Query::try_from(query.ok_or_else(|| argument("missing RRD history query"))?)?;
        Ok(move |session: &Session| Ok(sample_rrd_history(session, query)?))
    })
}

/// Releases the sample and its borrowed text. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_sample_free(_: Option<Box<Sample>>) {}

/// Copies sample metadata. Text borrows the sample.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_sample_info(sample: Option<&Sample>, output: Out<'_, RrdInfo>) -> bool {
    write_view(output, sample.map(RrdInfo::from))
}

/// Copies one row of numeric values. The row can outlive the sample.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_sample_row(
    sample: Option<&Sample>,
    index: usize,
    output: Out<'_, RrdRow>,
) -> bool {
    write_view(
        output,
        sample
            .and_then(|sample| sample.history.rows.get(index))
            .map(RrdRow::from),
    )
}
