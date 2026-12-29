// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_transport::HttpReply;
use bigip_transport_shell_over_rest::{finished, quoted, script, steps};
use serde_json::json;

use super::async_connection::{read_json, verify_identity};
use super::{Call, Class, Delivery, DeviceIdentity, HttpRequest, Problem};
use crate::stats::persistence::{
    MAX_REPLY_BYTES, PERSISTENCE_TITLE, PersistenceCount, PersistenceQuery, RECORD_TOTAL,
};

const BASH: &str = "/mgmt/tm/util/bash";
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const REPORT: &str = "bigip-persistence-count-v1: ";

/// Counts one scoped persistence selection over an asynchronous management carrier.
///
/// The carrier must bind every request to the same authenticated HTTPS origin,
/// reject redirects and bound responses. The appliance projects the native reply
/// to a count before it leaves the device. This requires the REST bash utility
/// and its native tools, and sends the scoped command exactly once.
///
/// # Errors
/// Invalid input, refusal, cancellation, an incomplete result or a device/build mismatch.
pub async fn persistence_count_over<F, Reply>(
    call: &Call,
    expected: &DeviceIdentity,
    query: PersistenceQuery,
    mut send: F,
) -> Result<PersistenceCount, Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    let request = count_request(&query)?;
    let read_started_at = bigip_call::clock::wall_time();
    verify_identity(call, expected, &mut send, BASH).await?;
    let (body, _) = read_json(call, &mut send, request, steps::COMMAND.class)
        .await
        .map_err(|problem| {
            // A utility failure may reflect native output. Never expose it in the error.
            Problem::new(
                problem.class,
                &problem.code,
                "the scoped persistence utility read failed",
            )
            .delivered(problem.delivery)
        })?;
    if body["kind"] != "tm:util:bash:runstate" {
        return Err(unproved());
    }
    let output = body["commandResult"].as_str().ok_or_else(unproved)?;
    let records = projected_count(output)?;
    verify_identity(call, expected, &mut send, BASH).await?;
    Ok(PersistenceCount {
        device: expected.clone(),
        query,
        read_started_at,
        records,
    })
}

fn shell_word(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn projection(query: &PersistenceQuery) -> Result<String, Problem> {
    let command = shell_word(&query.command()?);
    let title = shell_word(PERSISTENCE_TITLE);
    let footer = shell_word(RECORD_TOTAL);
    let report = shell_word(REPORT);
    Ok(format!(
        "set -- {command} {MAX_REPLY_BYTES} {title} {footer} {report}\n{}",
        include_str!("persistence-count.sh")
    ))
}

fn count_request(query: &PersistenceQuery) -> Result<HttpRequest, Problem> {
    let command = projection(query)?;
    let arguments = format!("-c \"{}\"", quoted(&script(&command, None)));
    let body = json!({"command": "run", "utilCmdArgs": arguments}).to_string();
    if body.len() > MAX_REQUEST_BYTES {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.transport.request",
            "the persistence scope is too large for the utility request",
        )
        .delivered(Delivery::NotSent));
    }
    Ok(HttpRequest::new("POST", BASH)
        .header("Accept", "application/json")
        .json(&body))
}

fn projected_count(output: &str) -> Result<u64, Problem> {
    if output.len() > 128 {
        return Err(unproved());
    }
    let (summary, status) =
        finished(output).map_err(|problem| unproved().delivered(problem.delivery))?;
    if status != 0 {
        return Err(unproved());
    }
    let digits = summary
        .strip_suffix('\n')
        .and_then(|line| line.strip_prefix(REPORT))
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or_else(unproved)?;
    digits
        .parse::<u64>()
        .ok()
        .filter(|count| *count <= MAX_REPLY_BYTES as u64)
        .ok_or_else(unproved)
}

fn unproved() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.persistence.reply",
        "the persistence utility did not prove a complete count",
    )
    .delivered(Delivery::Answered)
}
