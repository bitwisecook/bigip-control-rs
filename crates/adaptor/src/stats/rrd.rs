// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded history from the appliance's fixed RRD datasets.

use std::{collections::BTreeSet, num::NonZeroU32, time::SystemTime};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_transport::{ShellCarrier, ShellRequest};
use serde::{Deserialize, Serialize};

pub mod archive;

const MAX_BYTES: usize = 32 * 1024;
const MAX_ROWS: usize = 512;

/// The BIG-IP RRD datasets exercised by the appliance observer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dataset {
    /// CPU ratio and idle time.
    Cpu,
    /// TMM memory size and use.
    Memory,
    /// Inbound and outbound throughput.
    Throughput,
    /// Current client- and server-side connections.
    Connections,
}

impl Dataset {
    /// The two columns in the result, in stable order.
    #[must_use]
    pub const fn columns(self) -> [&'static str; 2] {
        match self {
            Self::Cpu => ["Rratio", "Ridle"],
            Self::Memory => ["Rtmmmemory", "Rtmmused"],
            Self::Throughput => ["tput_bytes_in", "tput_bytes_out"],
            Self::Connections => ["curclientconns", "curserverconns"],
        }
    }

    const fn filename(self) -> &'static str {
        match self {
            Self::Cpu => "/var/rrd/rollupcpu",
            Self::Memory => "/var/rrd/memory",
            Self::Throughput => "/var/rrd/throughput",
            Self::Connections => "/var/rrd/connections",
        }
    }
}

/// A bounded AVERAGE history request. The timestamps are Unix seconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Query {
    dataset: Dataset,
    start: u64,
    end: u64,
    resolution: NonZeroU32,
}

impl Query {
    /// Selects one fixed dataset, a positive absolute time window and a
    /// requested resolution. Rows have timestamps in the interval (start, end].
    /// The tool may select a different archive cadence, which the result reports.
    ///
    /// # Errors
    /// A zero resolution, invalid window, or projected row count over the read budget.
    pub fn new(dataset: Dataset, start: u64, end: u64, resolution: u32) -> Result<Self, Problem> {
        let Some(resolution) = NonZeroU32::new(resolution) else {
            return Err(argument("RRD resolution must be positive"));
        };
        if start == 0 || end <= start || end > i64::MAX as u64 {
            return Err(argument(
                "RRD history requires an increasing absolute time window",
            ));
        }
        if (end - start).div_ceil(u64::from(resolution.get())) > MAX_ROWS as u64 {
            return Err(argument("RRD history exceeds the requested row budget"));
        }
        Ok(Self {
            dataset,
            start,
            end,
            resolution,
        })
    }

    /// The requested dataset.
    #[must_use]
    pub const fn dataset(self) -> Dataset {
        self.dataset
    }

    /// The exclusive lower timestamp, in Unix seconds.
    #[must_use]
    pub const fn start(self) -> u64 {
        self.start
    }

    /// The inclusive upper timestamp, in Unix seconds.
    #[must_use]
    pub const fn end(self) -> u64 {
        self.end
    }

    /// The requested spacing, in seconds.
    #[must_use]
    pub const fn resolution(self) -> u32 {
        self.resolution.get()
    }

    fn command(self) -> ShellRequest {
        // Do not let an inherited rrdcached setting turn a read into a daemon flush.
        ShellRequest::new(format!(
            "unset RRDCACHED_ADDRESS || exit 1; set -o pipefail; LC_ALL=C timeout -k 1 3 rrdtool fetch {} AVERAGE --resolution {} --start {} --end {} | head -c {}",
            self.dataset.filename(),
            self.resolution,
            self.start,
            self.end,
            MAX_BYTES + 1,
        ))
    }
}

/// One consolidated sample in the dataset's column order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Row {
    /// The end of the consolidated interval, in Unix seconds.
    pub unix_seconds: u64,
    /// A missing value is the RRD's unknown marker.
    pub values: [Option<f64>; 2],
}

/// Bounded rows decoded from the appliance's RRD fetch response.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct History {
    /// The dataset and requested time window.
    pub query: Query,
    /// The native column names, in the same order as the row values.
    pub columns: [&'static str; 2],
    /// The cadence established by consecutive timestamps, when known.
    pub observed_step_seconds: Option<u64>,
    /// All decoded rows in the requested window.
    pub rows: Vec<Row>,
}

/// One history observation attributed to the same member and build before and after the read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sample {
    /// The verified appliance identity.
    pub device: DeviceIdentity,
    /// When the sampler started verifying the appliance.
    pub read_started_at: SystemTime,
    /// The bounded AVERAGE rows.
    pub history: History,
}

/// Reads one fixed RRD dataset over a caller's authenticated appliance shell.
/// Use the REST sampler for reads with a checked member and build.
///
/// # Errors
/// A refused, interrupted or oversized read, or invalid RRD evidence.
pub fn fetch(call: &Call, shell: &impl ShellCarrier, query: Query) -> Result<History, Problem> {
    let call = &call.fresh();
    call.check()?;
    let reply = shell.read(call, &query.command())?.finished()?;
    call.check()
        .map_err(|error| error.delivered(Delivery::Answered))?;
    if reply.stdout.len() > MAX_BYTES {
        return Err(budget());
    }
    if reply.exit == Some(124) {
        return Err(Problem::new(
            Class::Deadline,
            "bigip.rrd.deadline",
            "the appliance RRD read expired",
        )
        .delivered(Delivery::Answered));
    }
    if reply.exit != Some(0) || !reply.stderr.is_empty() {
        return Err(Problem::new(
            Class::Refused,
            "bigip.rrd.fetch",
            "the appliance refused the RRD read",
        )
        .delivered(Delivery::Answered));
    }
    decode_history(call, query, &reply.stdout)
}

/// Decodes a saved AVERAGE fetch response using the same bounds and column rules as a live read.
/// The result has no appliance identity or collection timestamp.
///
/// # Errors
/// Invalid or oversized output, or an interrupted call.
pub fn decode_history(call: &Call, query: Query, bytes: &[u8]) -> Result<History, Problem> {
    call.check()?;
    if bytes.len() > MAX_BYTES {
        return Err(budget());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("invalid RRD reply encoding"))?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| invalid("missing RRD column names"))?;
    let names: Vec<_> = header.split_ascii_whitespace().collect();
    let unique: BTreeSet<_> = names.iter().collect();
    if unique.len() != names.len() {
        return Err(invalid("duplicate RRD column name"));
    }
    let columns = query.dataset.columns();
    let positions = columns.map(|column| names.iter().position(|name| *name == column));
    let [Some(first), Some(second)] = positions else {
        return Err(invalid("missing the selected RRD columns"));
    };
    let mut last = None;
    let mut step = None;
    let mut rows = Vec::new();
    for (count, line) in lines.enumerate() {
        call.check()
            .map_err(|error| error.delivered(Delivery::Answered))?;
        if count == MAX_ROWS + 2 {
            return Err(budget());
        }
        let (time, values) = line
            .split_once(':')
            .ok_or_else(|| invalid("missing RRD row timestamp"))?;
        let time: u64 = time
            .trim()
            .parse()
            .map_err(|_| invalid("invalid RRD row timestamp"))?;
        if let Some(previous) = last {
            let interval = time
                .checked_sub(previous)
                .filter(|delta| *delta > 0)
                .ok_or_else(|| invalid("RRD timestamps do not increase"))?;
            if *step.get_or_insert(interval) != interval {
                return Err(invalid("RRD cadence changed within the response"));
            }
        }
        last = Some(time);
        let values = values
            .split_ascii_whitespace()
            .map(value)
            .collect::<Result<Vec<_>, _>>()?;
        if values.len() != names.len() {
            return Err(invalid("incomplete RRD row"));
        }
        if time > query.start && time <= query.end {
            if rows.len() == MAX_ROWS {
                return Err(budget());
            }
            rows.push(Row {
                unix_seconds: time,
                values: [values[first], values[second]],
            });
        }
    }
    if rows.is_empty() {
        return Err(invalid("no RRD samples fall in the requested window"));
    }
    Ok(History {
        query,
        columns,
        observed_step_seconds: step,
        rows,
    })
}

fn value(text: &str) -> Result<Option<f64>, Problem> {
    if text
        .trim_start_matches(['-', '+'])
        .eq_ignore_ascii_case("nan")
    {
        return Ok(None);
    }
    text.parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map(Some)
        .ok_or_else(|| invalid("invalid RRD sample value"))
}

fn argument(message: &'static str) -> Problem {
    Problem::new(Class::Invalid, "bigip.rrd.query", message).delivered(Delivery::NotSent)
}

fn invalid(message: &'static str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rrd.reply", message).delivered(Delivery::Answered)
}

fn budget() -> Problem {
    Problem::new(
        Class::Exhausted,
        "bigip.rrd.budget",
        "RRD history exceeded the response budget",
    )
    .delivered(Delivery::Answered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bigip_transport::ShellReply;

    const BODY: &[u8] = b"extra Ridle Rratio

1699999980: 0 99 1
1700000040: 7 -nan 0
1700000100: 6 9.5e1 5
1700000160: 3 98 2
";

    fn query() -> Query {
        Query::new(Dataset::Cpu, 1_700_000_000, 1_700_000_110, 30).unwrap()
    }

    struct Shell(ShellReply);

    impl ShellCarrier for Shell {
        fn run(&self, _: &Call, _: &ShellRequest) -> Result<ShellReply, Problem> {
            panic!("the sampler must use the read carrier");
        }

        fn read(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            assert_eq!(
                request.command,
                "unset RRDCACHED_ADDRESS || exit 1; set -o pipefail; LC_ALL=C timeout -k 1 3 rrdtool fetch /var/rrd/rollupcpu AVERAGE --resolution 30 --start 1700000000 --end 1700000110 | head -c 32769"
            );
            assert!(request.input.is_none());
            assert!(!request.secret);
            Ok(self.0.clone())
        }
    }

    #[test]
    fn reads_columns_in_order_and_reports_actual_step_without_padding() {
        let reply = ShellReply {
            stdout: BODY.to_vec(),
            exit: Some(0),
            ..ShellReply::default()
        };
        let history = fetch(&Call::new(), &Shell(reply), query()).unwrap();
        assert_eq!(history.observed_step_seconds, Some(60));
        assert_eq!(history.columns, ["Rratio", "Ridle"]);
        assert_eq!(
            history.rows,
            [
                Row {
                    unix_seconds: 1_700_000_040,
                    values: [Some(0.), None]
                },
                Row {
                    unix_seconds: 1_700_000_100,
                    values: [Some(5.), Some(95.)]
                },
            ]
        );
    }

    struct Unreachable;
    impl ShellCarrier for Unreachable {
        fn run(&self, _: &Call, _: &ShellRequest) -> Result<ShellReply, Problem> {
            panic!("cancelled read was sent");
        }
    }

    #[test]
    fn a_bad_window_or_cancelled_call_fails_before_the_shell() {
        for (start, end, resolution) in [
            (0, 60, 60),
            (60, 60, 60),
            (60, 90, 0),
            (1, 600, 1),
            (1, u64::MAX, 1),
        ] {
            assert_eq!(
                Query::new(Dataset::Memory, start, end, resolution)
                    .unwrap_err()
                    .delivery,
                Delivery::NotSent
            );
        }
        let call = Call::new();
        call.cancel();
        assert!(fetch(&call, &Unreachable, query()).is_err());
    }

    #[test]
    fn rejects_missing_or_malformed_rows_and_cadence() {
        for malformed in [
            "Rratio Rratio
1700000040: 1 2",
            "Rratio Ridle
1700000040: 1",
            "Rratio Ridle
1700000040: inf 1",
            "Rratio Ridle
1700000040: 1 2
1700000040: 3 4",
            "Rratio Ridle
1700000040: 1 2
1700000100: 3 4
1700000130: 5 6",
            "Rratio unused
1700000040: 1 2",
            "Rratio Ridle
1699999980: 0 99",
        ] {
            assert_eq!(
                decode_history(&Call::new(), query(), malformed.as_bytes())
                    .unwrap_err()
                    .code,
                "bigip.rrd.reply"
            );
        }
    }

    #[test]
    fn never_decodes_incomplete_or_overbudget_transport_replies() {
        for (exit, size, class) in [
            (None, 0, Class::Unavailable),
            (Some(1), 0, Class::Refused),
            (Some(124), 0, Class::Deadline),
            (Some(141), MAX_BYTES + 1, Class::Exhausted),
        ] {
            let reply = ShellReply {
                stdout: vec![b'x'; size],
                exit,
                ..ShellReply::default()
            };
            assert_eq!(
                fetch(&Call::new(), &Shell(reply), query())
                    .unwrap_err()
                    .class,
                class
            );
        }
    }
}
