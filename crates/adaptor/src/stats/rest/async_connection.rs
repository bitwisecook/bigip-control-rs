// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_call::RetryClass;
use bigip_driver_rest::{local_member, native_error, software_version};
use bigip_transport::HttpReply;
use serde_json::Value;

use super::{
    Call, Class, ConnectionLookup, ConnectionLookupSample, Delivery, DeviceIdentity, HttpRequest,
    Problem, connection_path, connection_rows, steps,
};

const VERSION: &str = "/mgmt/tm/sys/version";
const MEMBER: &str = "/mgmt/tm/cm/device";

/// Reads connection evidence over an asynchronous management carrier.
///
/// The carrier must bind all requests to the same authenticated HTTPS origin,
/// reject redirects, bound response bodies and stop waiting when cancelled.
/// `page_path` checks links against that origin. The SDK makes each read once,
/// verifies the expected member and build before and after the table, and
/// validates the same filters and row budget as the synchronous REST driver.
///
/// # Errors
/// Invalid input, a failed exchange, an unproved reply or device identity, or
/// a cancelled or expired call. No partial observation is returned.
pub async fn lookup_connections_over<F, Reply>(
    call: &Call,
    expected: &DeviceIdentity,
    query: ConnectionLookup,
    mut send: F,
    page_path: impl FnOnce(&str) -> Option<String>,
) -> Result<ConnectionLookupSample, Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    query.validate()?;
    let read_started_at = bigip_call::clock::wall_time();
    let options = query.options();
    let path = connection_path(&options);
    verify_identity(call, expected, &mut send, &path).await?;
    let (body, warning) = read_json(call, &mut send, get(&path), steps::READ.class).await?;
    let connections = body
        .get("selfLink")
        .and_then(Value::as_str)
        .and_then(page_path)
        .and_then(|target| {
            connection_rows(&body, &target, &options, Some(query.max_rows()), |row| {
                query.matches(row)
            })
        })
        .ok_or_else(|| unproved(&path))?;
    verify_identity(call, expected, &mut send, &path).await?;
    Ok(ConnectionLookupSample {
        device: expected.clone(),
        query,
        read_started_at,
        connections: connections?,
        warning,
    })
}

pub(super) async fn verify_identity<F, Reply>(
    call: &Call,
    expected: &DeviceIdentity,
    send: &mut F,
    subject: &str,
) -> Result<(), Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    let (version, _) = read_json(call, send, get(VERSION), steps::READ.class).await?;
    let (version, build) = software_version(&version).ok_or_else(|| unproved(VERSION))?;
    let (member, _) = read_json(call, send, get(MEMBER), steps::READ.class).await?;
    let member = local_member(&member).ok_or_else(|| unproved(MEMBER))?;
    if *expected
        != (DeviceIdentity {
            member,
            version,
            build,
        })
    {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.device.identity-changed",
            format!("the snapshot belongs to another device or build: {subject}"),
        )
        .delivered(Delivery::Answered));
    }
    Ok(())
}

fn get(path: &str) -> HttpRequest {
    HttpRequest::new("GET", path).header("Accept", "application/json")
}

pub(super) async fn read_json<F, Reply>(
    call: &Call,
    send: &mut F,
    request: HttpRequest,
    class: RetryClass,
) -> Result<(Value, Option<String>), Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    call.check()?;
    let path = request.path.clone();
    let reply = send(request).await?;
    call.check()
        .map_err(|problem| problem.delivered(Delivery::Answered))?;
    match reply.status {
        200 => {}
        400..=599 => return Err(native_error(reply.status, &reply.body, class)),
        _ => return Err(unproved(&path)),
    }
    let body = serde_json::from_slice(&reply.body).map_err(|_| unproved(&path))?;
    let warning = reply
        .headers
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("x-f5-api-status"))
        .map(|(_, warning)| warning);
    Ok((body, warning))
}

fn unproved(path: &str) -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.rest.reply",
        format!("unexpected reply for {path}"),
    )
    .delivered(Delivery::Answered)
}
