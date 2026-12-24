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
    /// The class of a document that is only one object, such as `Pool`.
    #[serde(default)]
    class: Option<String>,
    document: Value,
}

/// The class of each block, the target of each link, and what does not follow
/// the types.
pub fn read(input: Value) -> Result<Value, Failure> {
    let Input {
        engine,
        class,
        document,
    } = serde_json::from_value(input)?;
    let schema = Schema::of(&engine)
        .ok_or_else(|| Failure::invalid("the engine is not one that has types"))?;
    let root = match class {
        Some(class) => schema
            .root_of(&class)
            .ok_or_else(|| Failure::invalid("the engine has no such class"))?,
        None => schema.root.clone(),
    };
    let findings: Vec<_> = schema
        .check_as(&root, &document)
        .iter()
        .map(finding)
        .collect();
    Ok(json!({
        "engine": schema.document,
        "version": schema.version,
        "blocks": schema.outline_as(&root, &document),
        "links": schema.links_as(&root, &document),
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
            json!([{"path": "/Common/internal/interfaces/0/name", "name": "1.1", "target":
                {"in": "device", "path": "1.1", "kinds": ["net/interface"]}},
                {"path": "/Common/self/vlan", "name": "internal", "target":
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
    fn a_document_can_be_one_object_of_a_class() {
        let pool = json!({"class": "Pool", "members": [{"servicePort": 80}]});
        let reply = read(json!({"engine": "as3", "class": "Pool", "document": pool})).unwrap();
        assert_eq!(reply["blocks"][0], json!({"path": "", "class": "Pool"}));
        assert_eq!(reply["findings"], json!([]));
        assert!(read(json!({"engine": "as3", "class": "Pol", "document": pool})).is_err());
    }

    #[test]
    fn another_engine_is_refused() {
        assert!(read(json!({"engine": "other", "document": {}})).is_err());
    }
}
