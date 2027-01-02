// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A new catch-all routing draft with one ASM action and its native folder.

use bigip_adaptor::port::{Step, Unit};
use bigip_object::{ObjectRef, Presence, Value};
use serde_json::json;

use crate::{Call, Error, Problem, Read, baseline::ha::DeltaEntry, blocking::Device};

use super::{baseline_changed, group_assignment, policy_flag, rooted_native_name, scope};

#[derive(Debug)]
pub(super) struct WafDraft {
    published: ObjectRef,
    draft: ObjectRef,
    folder: ObjectRef,
    rule: String,
    waf: ObjectRef,
}

impl WafDraft {
    pub(super) fn from_unit(unit: &Unit) -> Result<Option<Self>, Problem> {
        if unit.key.kind.path() != "ltm/policy" {
            return Ok(None);
        }
        let published = unit.key.name.as_deref().ok_or_else(scope)?;
        let (partition, leaf) = published.rsplit_once('/').ok_or_else(scope)?;
        let partition_name = unit.partition();
        let [Step::Rest { method, path, body }] = unit.steps.as_slice() else {
            return Err(scope());
        };
        let Some([rule]) = body["rules"].as_array().map(Vec::as_slice) else {
            return Err(scope());
        };
        let Some([action]) = rule["actions"].as_array().map(Vec::as_slice) else {
            return Err(scope());
        };
        let rule_name = rule["name"].as_str().ok_or_else(scope)?;
        let waf = action["policy"].as_str().ok_or_else(scope)?;
        if unit.route != "route:rest-object:1+route:rest-part:1"
            || !unit.operations.is_empty()
            || !unit.expect.is_empty()
            || method != "POST"
            || path != "/mgmt/tm/ltm/policy"
            || !rooted_native_name(published)
            || !rooted_native_name(waf)
            || rule_name.is_empty()
            || !rule_name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || body
                != &json!({
                    "name": leaf, "partition": partition_name, "subPath": "Drafts",
                    "strategy": "/Common/first-match",
                    "rules": [{
                        "name": rule_name, "ordinal": 0,
                        "actions": [{"name": "0", "asm": true, "enable": true, "policy": waf}]
                    }]
                })
        {
            return Err(scope());
        }
        let folder = format!("{partition}/Drafts");
        Ok(Some(Self {
            published: unit.key.clone(),
            draft: ObjectRef::new("ltm/policy", &format!("{folder}/{leaf}")),
            folder: ObjectRef::new("sys/folder", &folder),
            rule: rule_name.to_owned(),
            waf: ObjectRef::new("asm/policy", waf),
        }))
    }

    pub(super) fn folder_exists(
        &self,
        call: &Call,
        device: &Device,
        group: &str,
    ) -> Result<bool, Error> {
        let unavailable = |message| baseline_changed(device.authority(), message);
        let view = device.config_sync_read(
            &call.fresh(),
            &Read::keys([
                self.published.clone(),
                self.draft.clone(),
                self.folder.clone(),
                self.waf.clone(),
            ]),
        )?;
        if [&self.published, &self.draft].into_iter().any(|key| {
            !view
                .observation(key)
                .is_some_and(|seen| seen.presence == Presence::Absent)
        }) {
            return Err(
                unavailable("the new routing policy and its draft must both be absent").into(),
            );
        }
        if !view.observation(&self.waf).is_some_and(|policy| {
            policy.presence == Presence::Present
                && policy.field("active").value() == Some(&Value::Flag(true))
        }) {
            return Err(
                unavailable("the draft references a WAF policy without proven activation").into(),
            );
        }
        let folder = view
            .observation(&self.folder)
            .ok_or_else(|| unavailable("the draft folder's presence could not be established"))?;
        if folder.presence == Presence::Absent {
            return Ok(false);
        }
        if folder.presence != Presence::Present
            || !policy_flag(folder.field("inherited-devicegroup").value(), true)
            || !group_assignment(folder.field("device-group").value(), group)
            || !policy_flag(folder.field("inherited-traffic-group").value(), true)
            || !group_assignment(
                folder.field("traffic-group").value(),
                "/Common/traffic-group-local-only",
            )
        {
            return Err(unavailable(
                "the draft folder does not inherit the reviewed sync-only group assignments",
            )
            .into());
        }
        Ok(true)
    }

    pub(super) fn delta(
        &self,
        folder_exists: bool,
        group: &str,
    ) -> Result<Vec<DeltaEntry>, Problem> {
        let draft = self.draft.name.as_deref().ok_or_else(scope)?;
        let waf = self.waf.name.as_deref().ok_or_else(scope)?;
        let mut delta = vec![DeltaEntry::waf_policy_draft_created(draft, &self.rule, waf)];
        if !folder_exists {
            let folder = self.folder.name.as_deref().ok_or_else(scope)?;
            delta.push(DeltaEntry::policy_draft_folder_created(folder, group));
        }
        Ok(delta)
    }

    pub(super) fn folder(&self) -> &ObjectRef {
        &self.folder
    }

    pub(super) fn waf(&self) -> &ObjectRef {
        &self.waf
    }
}

#[cfg(test)]
#[test]
fn a_waf_draft_binds_its_exact_rule_and_accounts_for_a_new_folder() {
    use bigip_adaptor::port::Guarantee;

    let mut unit = Unit {
        key: ObjectRef::new("ltm/policy", "/Test/shop"),
        route: "route:rest-object:1+route:rest-part:1".into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: None,
        baseline_digest: String::new(),
        fence: String::new(),
        guard: Vec::new(),
        joined: Vec::new(),
        steps: vec![Step::Rest {
            method: "POST".into(),
            path: "/mgmt/tm/ltm/policy".into(),
            body: json!({
                "name": "shop", "partition": "Test", "subPath": "Drafts",
                "strategy": "/Common/first-match",
                "rules": [{
                    "name": "protect", "ordinal": 0,
                    "actions": [{"name": "0", "asm": true, "enable": true, "policy": "/Common/waf"}]
                }]
            }),
        }],
        footprint: Vec::new(),
        expect: Vec::new(),
        needs: Vec::new(),
        operations: Vec::new(),
    };
    let draft = WafDraft::from_unit(&unit).unwrap().unwrap();
    let existing = draft.delta(true, "/Common/sync").unwrap();
    assert_eq!(
        existing,
        [DeltaEntry::waf_policy_draft_created(
            "/Test/Drafts/shop",
            "protect",
            "/Common/waf",
        )]
    );
    let new = draft.delta(false, "/Common/sync").unwrap();
    assert_eq!(new[0], existing[0]);
    assert_eq!(
        new[1],
        DeltaEntry::policy_draft_folder_created("/Test/Drafts", "/Common/sync")
    );

    let Step::Rest { body, .. } = &mut unit.steps[0] else {
        unreachable!();
    };
    body["rules"][0]["actions"][0]["enable"] = json!(false);
    assert!(WafDraft::from_unit(&unit).is_err());
}
