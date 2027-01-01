// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    View,
    tls::{self, Ciphers, Side},
};
use serde_json::{Value as Json, json};

use crate::certificate_expiry::unix_nanoseconds;

pub(crate) fn certificates(view: &View) -> String {
    let findings = tls::certificates(view);
    let certificates: Vec<_> = findings
        .certificates
        .into_iter()
        .map(|certificate| {
            json!({
                "path": certificate.path.to_string(),
                "position": certificate.position,
                "subject": certificate.subject,
                "issuer": certificate.issuer,
                "expiresUnixNs": unix_nanoseconds(certificate.expires),
                "key": {
                    "algorithm": certificate.key.algorithm.to_string(),
                    "bits": certificate.key.bits,
                    "curve": certificate.key.curve,
                }
            })
        })
        .collect();
    let unread: Vec<_> = findings
        .unread
        .into_iter()
        .map(|file| json!({"path": file.path, "reason": file.reason}))
        .collect();
    json!({"certificates": certificates, "unread": unread}).to_string()
}

pub(crate) fn ssl_profiles(view: &View) -> Result<String, String> {
    let profiles = tls::ssl_profiles(view).map_err(|error| error.to_string())?;
    let profiles: Vec<Json> = profiles
        .into_iter()
        .map(|profile| {
            let side = match profile.side {
                Side::Client => "clientside",
                Side::Server => "serverside",
            };
            let ciphers = profile.ciphers.map(|ciphers| match ciphers {
                Ciphers::Suites(suites) => json!({"kind": "suites", "value": suites}),
                Ciphers::Group(path) => json!({"kind": "group", "value": path.to_string()}),
            });
            json!({
                "path": profile.path.to_string(),
                "side": side,
                "ciphers": ciphers,
                "postQuantumGroups": profile.post_quantum,
            })
        })
        .collect();
    Ok(json!(profiles).to_string())
}
