// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What the types of an engine say about a document of AS3, FAST or
//! Declarative Onboarding. The reply has no value of the document, except the
//! names in its links.

use bigip_control::application::document::{Finding, Schema};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    engine: String,
    document: Value,
}

/// The class of each block, the target of each link, and what does not follow
/// the types.
pub fn read(input: Value) -> Result<Value, Failure> {
    let Input { engine, document } = serde_json::from_value(input)?;
    let schema = Schema::of(&engine)
        .ok_or_else(|| Failure::invalid("the engine must be as3, do or fast"))?;
    let findings: Vec<_> = schema.check(&document).iter().map(finding).collect();
    Ok(json!({
        "engine": schema.document,
        "version": schema.version,
        "blocks": schema.outline(&document),
        "links": schema.links(&document),
        "findings": findings,
    }))
}

fn finding(finding: &Finding) -> Value {
    let mut json = json!(finding);
    json["level"] = json!(finding.level());
    json["text"] = finding.to_string().into();
    json
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_has_the_blocks_the_links_and_the_findings() {
        let document = json!({"class": "Device", "schemaVersion": "1.47.0", "Common": {
            "class": "Tenant",
            "internal": {"class": "VLAN", "interfaces": [{"name": "1.1"}], "tag": "fixture-secret"},
            "self": {"class": "SelfIp", "address": "192.0.2.1/24", "vlan": "internal"},
        }});
        let reply = read(json!({"engine": "do", "document": document})).unwrap();
        let blocks = reply["blocks"].as_array().unwrap();
        let vlan = json!({"path": "/Common/internal", "class": "VLAN"});
        assert!(blocks.contains(&vlan), "{blocks:?}");
        assert_eq!(
            reply["links"],
            json!([{"path": "/Common/self/vlan", "name": "internal", "target":
                {"in": "document", "path": "/Common/internal", "class": "VLAN", "expected": true}}])
        );
        assert_eq!(
            reply["findings"],
            json!([{"path": "/Common/internal/tag", "rule": "type", "expected": ["integer"],
                "level": "error", "text": "/Common/internal/tag: expected integer"}])
        );
        assert!(!reply.to_string().contains("fixture-secret"));
    }

    #[test]
    fn another_engine_is_refused() {
        assert!(read(json!({"engine": "other", "document": {}})).is_err());
    }
}
