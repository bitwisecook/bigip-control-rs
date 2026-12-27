// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded log reads from one BIG-IP member.

use std::{
    num::{NonZeroU16, NonZeroUsize},
    time::SystemTime,
};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_transport::HttpExchange;
use serde::Serialize;

use super::{DecodeLimit, LTM_LOG, RestSamples, TOO_MANY_LINES, log_text, no_record, utc};

/// An explicit log read. There is no default log or unfiltered request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogRequest {
    /// Ask the LTM log endpoint for one UTC window.
    Ltm(LtmLogWindow),
    /// An audit-log request needs a qualified carrier and an audit read grant.
    /// Current adaptor drivers refuse it before sending a request.
    Audit { max_lines: NonZeroU16 },
}

/// Native time and line selectors for the LTM log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LtmLogWindow {
    /// The start of the window, rounded down to a whole UTC second.
    pub since: SystemTime,
    /// Its end, rounded down to a whole UTC second. `None` lets BIG-IP use its
    /// current time as the end of the window.
    pub until: Option<SystemTime>,
    /// The line cap sent to BIG-IP and checked on its reply.
    pub max_lines: NonZeroU16,
    /// The maximum successful reply body bytes passed to the log decoder.
    pub max_decode_bytes: NonZeroUsize,
}

impl LtmLogWindow {
    /// The exact REST path of this request, without opening a session.
    ///
    /// # Errors
    /// `bigip.log.window` for a time outside UTC years 1970–9999 or an
    /// explicit end that is no later than its start at whole-second precision.
    pub fn rest_path(self) -> Result<String, Problem> {
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.log.window",
                "use UTC times from 1970 to 9999 with the end after the start",
            )
        };
        let start = utc(self.since).ok_or_else(invalid)?;
        let end = match self.until {
            Some(until) => {
                let end = utc(until).ok_or_else(invalid)?;
                if end <= start {
                    return Err(invalid());
                }
                end
            }
            None => "indefinite".into(),
        };
        Ok(format!(
            "{LTM_LOG}?options=range,{start}--{end},lines,{}",
            self.max_lines
        ))
    }
}

/// The appliance evidence for one capped LTM log read.
#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct LogSample {
    /// The member and running build checked before and after the read.
    pub device: DeviceIdentity,
    /// The REST path with the exact UTC and line selectors.
    pub rest_path: String,
    /// Log lines in the order the member returned them.
    pub text: String,
    /// The number of lines the member returned.
    pub line_count: usize,
    /// Whether the reply hit the cap or reported an empty window.
    pub coverage: LogCoverage,
    /// The native API status warning when the successful reply included one.
    pub warning: Option<String>,
}

impl std::fmt::Debug for LogSample {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.debug_struct("LogSample")
            .field("device", &self.device)
            .field("rest_path", &self.rest_path)
            .field("line_count", &self.line_count)
            .field("coverage", &self.coverage)
            .finish_non_exhaustive()
    }
}

/// What the reply establishes about the returned lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum LogCoverage {
    /// BIG-IP returned fewer lines than the cap. This only describes this reply.
    NativeReply,
    /// BIG-IP returned exactly the cap. There can be more lines in the window.
    LineCapReached,
    /// BIG-IP reported no records or returned an empty body of log text.
    /// This does not establish that the appliance logged no events.
    NoRecordsReported,
}

impl<E: HttpExchange> RestSamples<E> {
    /// Reads a bounded UTC window from this member's LTM log.
    ///
    /// BIG-IP applies the time window and line cap. The SDK keeps the native
    /// order and reports coverage of this reply. There is no paging, sorting
    /// or history completeness guarantee. In particular, BIG-IP can report
    /// no records when [its local date is ahead of UTC](https://my.f5.com/s/article/K000164442).
    ///
    /// # Errors
    /// An invalid window sends no request. Native maximum-line notices and
    /// replies over the byte or line limit return an answered problem. Role
    /// refusals, malformed replies and member changes also return a problem.
    pub fn read_ltm_log(&self, call: &Call, window: LtmLogWindow) -> Result<LogSample, Problem> {
        let path = window.rest_path()?;
        let reply = self.read(
            call,
            &path,
            Some(DecodeLimit {
                bytes: window.max_decode_bytes,
                code: "bigip.log.byte-limit",
            }),
            |body, warning| {
                if let Some(link) = body.get("selfLink")
                    && !self.matches_read_link(link.as_str()?, &path, false)
                {
                    return None;
                }
                let text = log_text(body)?;
                let lines = usize::from(window.max_lines.get());
                let mut count = 0;
                for line in text.lines() {
                    if line.starts_with(TOO_MANY_LINES) {
                        return Some(Err(log_limit(
                            "bigip.log.too-many-lines",
                            "BIG-IP refused the log window because it has too many lines",
                        )));
                    }
                    count += 1;
                    if count > lines {
                        return Some(Err(log_limit(
                            "bigip.log.line-limit",
                            "the REST response exceeded the requested line cap",
                        )));
                    }
                }
                Some(Ok((text.to_owned(), count, warning)))
            },
        );
        let (text, line_count, warning) = match reply {
            Err(problem) if no_record(&problem) => {
                self.driver.verify_appliance(call, &self.identity, &path)?;
                (String::new(), 0, None)
            }
            reply => reply??,
        };
        let coverage = match line_count {
            0 => LogCoverage::NoRecordsReported,
            rows if rows == usize::from(window.max_lines.get()) => LogCoverage::LineCapReached,
            _ => LogCoverage::NativeReply,
        };
        Ok(LogSample {
            device: self.identity.clone(),
            rest_path: path,
            text,
            line_count,
            coverage,
            warning,
        })
    }
}

fn log_limit(code: &str, message: &str) -> Problem {
    Problem::new(Class::Invalid, code, message).delivered(Delivery::Answered)
}
