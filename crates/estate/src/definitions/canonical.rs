// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{Digest, DocumentRole};

// Change this schema identifier when a trial release changes canonical semantics.
const SCHEMA_FINGERPRINT: &str = "50a1d83442c8cd43d61143239d364dc3f751dc8a63071171c3e492f3111d9ff7";

pub(super) fn digest(role: DocumentRole, value: &Value) -> Digest {
    let mut hash = Sha256::new();
    hash.update(b"[");
    string(&mut hash, role.tag());
    hash.update(b",");
    string(&mut hash, SCHEMA_FINGERPRINT);
    hash.update(b",");
    if role == DocumentRole::Assignment {
        let mut canonical = value.clone();
        for path in [
            "/subjectScope/sites",
            "/subjectScope/roles",
            "/subjectScope/classes",
            "/policyRefs",
        ] {
            if let Some(Value::Array(values)) = canonical.pointer_mut(path) {
                values.sort_by(|left, right| left.as_str().cmp(&right.as_str()));
            }
        }
        encode(&mut hash, &canonical);
    } else {
        encode(&mut hash, value);
    }
    hash.update(b"]");
    Digest(hash.finalize().into())
}

pub(super) fn digest_payload(tag: &str, value: &Value) -> Digest {
    let mut hash = Sha256::new();
    hash.update(b"[");
    string(&mut hash, tag);
    hash.update(b",");
    string(&mut hash, SCHEMA_FINGERPRINT);
    hash.update(b",");
    encode(&mut hash, value);
    hash.update(b"]");
    Digest(hash.finalize().into())
}

fn encode(hash: &mut Sha256, value: &Value) {
    match value {
        Value::Null => hash.update(b"null"),
        Value::Bool(true) => hash.update(b"true"),
        Value::Bool(false) => hash.update(b"false"),
        Value::Number(number) => hash.update(number.to_string()),
        Value::String(value) => string(hash, value),
        Value::Array(values) => {
            hash.update(b"[");
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    hash.update(b",");
                }
                encode(hash, value);
            }
            hash.update(b"]");
        }
        Value::Object(map) => {
            hash.update(b"{");
            // serde_json can use insertion order when a workspace consumer enables it.
            for (index, (key, value)) in map
                .iter()
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .enumerate()
            {
                if index > 0 {
                    hash.update(b",");
                }
                string(hash, key);
                hash.update(b":");
                encode(hash, value);
            }
            hash.update(b"}");
        }
    }
}

fn string(hash: &mut Sha256, value: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    hash.update(b"\"");
    let mut rest = value.as_bytes();
    while let Some(index) = rest
        .iter()
        .position(|&byte| matches!(byte, 0..=31 | b'"' | b'\\'))
    {
        let (prefix, special) = rest.split_at(index);
        hash.update(prefix);
        let Some((&byte, suffix)) = special.split_first() else {
            break;
        };
        match byte {
            b'"' => hash.update(b"\\\""),
            b'\\' => hash.update(b"\\\\"),
            _ => hash.update([
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 15)],
            ]),
        }
        rest = suffix;
    }
    hash.update(rest);
    hash.update(b"\"");
}
