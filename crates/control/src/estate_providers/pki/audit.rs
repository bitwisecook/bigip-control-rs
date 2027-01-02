// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Correlation of one `OpenBao` signing effect with a protected audit pair.

use std::fmt;

use bigip_orchestrator::estate::{definitions::Digest, inventory::Time};
use serde_json::Value;

use super::{scope_mismatch, uuid};
use crate::{Class, Problem};

/// A bounded JSON-lines audit cut from the authorized cluster's protected
/// audit sink. The sink must retain both events for the original signing
/// attempt, including the attempt header and issued serial number.
pub struct OpenBaoSigningAudit<'a> {
    pub cluster_id: &'a str,
    pub records: &'a [u8],
}

impl fmt::Debug for OpenBaoSigningAudit<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoSigningAudit")
            .field("cluster_id", &self.cluster_id)
            .finish_non_exhaustive()
    }
}

pub(super) struct AuditReceipt {
    pub request_id: String,
    pub serial: String,
    pub maximum_expiration: Time,
    pub proof: Digest,
}

impl OpenBaoSigningAudit<'_> {
    pub(super) fn find(
        &self,
        cluster: &str,
        path: &str,
        attempt: Digest,
    ) -> Result<Option<AuditReceipt>, Problem> {
        if self.cluster_id != cluster || self.records.len() > 4 * 1024 * 1024 {
            return Err(scope_mismatch());
        }
        let expected = attempt.to_string();
        let mut submission = None;
        let mut receipt: Option<(String, String, Time)> = None;
        for line in self
            .records
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let record: Value = serde_json::from_slice(line)
                .map_err(|_| invalid_audit("the OpenBao audit cut is not complete JSON lines"))?;
            let Some((id, maximum)) = matching_request(&record, &expected, path)? else {
                continue;
            };
            match record["type"].as_str() {
                Some("request") => {
                    let current = (id.to_owned(), maximum);
                    if submission.as_ref().is_some_and(|prior| prior != &current) {
                        return Err(invalid_audit(
                            "more than one OpenBao request matches this signing attempt",
                        ));
                    }
                    submission = Some(current);
                }
                Some("response") => {
                    let serial = record["response"]["data"]["serial_number"]
                        .as_str()
                        .filter(|serial| serial_number(serial))
                        .ok_or_else(|| {
                            invalid_audit(
                                "the correlated OpenBao response does not name one issued serial",
                            )
                        })?;
                    let actual = (id.to_owned(), serial.to_owned(), maximum);
                    if receipt.as_ref().is_some_and(|prior| prior != &actual) {
                        return Err(invalid_audit(
                            "more than one OpenBao response matches this signing attempt",
                        ));
                    }
                    receipt = Some(actual);
                }
                _ => {
                    return Err(invalid_audit(
                        "the correlated OpenBao audit event type is unknown",
                    ));
                }
            }
        }
        let (Some((submitted, expected_maximum)), Some((request_id, serial, maximum_expiration))) =
            (submission, receipt)
        else {
            return Ok(None);
        };
        if submitted != request_id || expected_maximum != maximum_expiration {
            return Err(invalid_audit(
                "the OpenBao request and response audit events disagree",
            ));
        }
        let proof = Digest::of(
            "estate.openbao-signing-audit",
            &(
                cluster,
                path,
                attempt,
                &request_id,
                &serial,
                maximum_expiration,
            ),
        )
        .map_err(|_| scope_mismatch())?;
        Ok(Some(AuditReceipt {
            request_id,
            serial,
            maximum_expiration,
            proof,
        }))
    }
}

fn matching_request<'a>(
    record: &'a Value,
    expected: &str,
    path: &str,
) -> Result<Option<(&'a str, Time)>, Problem> {
    let request = &record["request"];
    let headers = &request["headers"];
    let Some(attempt_header) = headers["x-estate-certificate-attempt"].as_array() else {
        return Ok(None);
    };
    if !attempt_header.iter().any(|entry| entry == expected) {
        return Ok(None);
    }
    let id = request["id"]
        .as_str()
        .filter(|id| uuid(id))
        .ok_or_else(|| {
            invalid_audit("the correlated OpenBao audit request has no immutable request ID")
        })?;
    if attempt_header.len() != 1
        || request["path"] != path
        || request["operation"] != "update"
        || !(record["error"].is_null() || record["error"] == "")
    {
        return Err(invalid_audit(
            "the correlated OpenBao audit event does not match the reviewed signing operation",
        ));
    }
    let Some([maximum]) = headers["x-estate-certificate-not-after"]
        .as_array()
        .map(Vec::as_slice)
    else {
        return Err(invalid_audit(
            "the correlated OpenBao audit event omitted the authorized expiration",
        ));
    };
    let maximum = Time(
        maximum
            .as_str()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| {
                invalid_audit("the correlated OpenBao expiration has an invalid value")
            })?,
    );
    Ok(Some((id, maximum)))
}

fn serial_number(value: &str) -> bool {
    let separator = if value.contains(':') { ':' } else { '-' };
    let mut octets = value.split(separator);
    value.len() <= 59
        && octets.clone().count() > 1
        && octets
            .all(|octet| octet.len() == 2 && octet.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn invalid_audit(message: &str) -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.incomplete-baseline",
        message,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CLUSTER: &str = "fixture-cluster";
    const PATH: &str = "pki/issuer/fixture-issuer/sign/fixture-role";
    const REQUEST_ID: &str = "aa000000-0000-0000-0000-000000000001";
    const OTHER_ID: &str = "bb000000-0000-0000-0000-000000000002";

    fn event(kind: &str, id: &str, attempt: Digest, serial: &str) -> Value {
        json!({
            "type": kind,
            "request": {
                "id": id, "path": PATH, "operation": "update",
                "headers": {
                    "x-estate-certificate-attempt": [attempt.to_string()],
                    "x-estate-certificate-not-after": ["1747353600"],
                },
            },
            "response": {"data": {"serial_number": serial}},
        })
    }

    fn find(records: &[Value], attempt: Digest) -> Result<Option<AuditReceipt>, Problem> {
        let cut = records
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        OpenBaoSigningAudit {
            cluster_id: CLUSTER,
            records: cut.as_bytes(),
        }
        .find(CLUSTER, PATH, attempt)
    }

    #[test]
    fn original_receipt_requires_both_events_and_ignores_unrelated_shapes() {
        let attempt = Digest::of("test-attempt", &1).unwrap();
        let start = event("request", REQUEST_ID, attempt, "");
        let reply = event("response", REQUEST_ID, attempt, "01:02:ff");
        assert!(
            find(std::slice::from_ref(&start), attempt)
                .unwrap()
                .is_none()
        );
        assert!(
            find(std::slice::from_ref(&reply), attempt)
                .unwrap()
                .is_none()
        );
        let unrelated = json!({"type":"response", "request":"different audit schema"});
        let receipt = find(&[reply.clone(), unrelated, start, reply], attempt)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.request_id, REQUEST_ID);
        assert_eq!(receipt.serial, "01:02:ff");
        assert_eq!(receipt.maximum_expiration, Time(1_747_353_600));
    }

    #[test]
    fn rejects_conflicting_receipts_and_unusable_serials() {
        let attempt = Digest::of("test-attempt", &1).unwrap();
        let start = event("request", REQUEST_ID, attempt, "");
        let reply = event("response", REQUEST_ID, attempt, "01:02:ff");
        let conflicting = event("response", REQUEST_ID, attempt, "01:02:ee");
        assert!(find(&[start.clone(), reply, conflicting], attempt).is_err());
        let replaced = event("response", OTHER_ID, attempt, "01:02:ff");
        assert!(find(&[start.clone(), replaced], attempt).is_err());
        let unsafe_path = event("response", REQUEST_ID, attempt, "../issuer");
        assert!(find(&[start, unsafe_path], attempt).is_err());
    }
}
