// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A new catch-all routing draft with one ASM action and its native folder.

use bigip_adaptor::port::{Step, Unit};
use bigip_object::{FieldState, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Change, policy_text};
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
        let (_, leaf) = published.rsplit_once('/').ok_or_else(scope)?;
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
        Ok(Some(Self::bridge(&unit.key, rule_name, waf)?))
    }

    pub(super) fn from_publication(unit: &Unit) -> Result<Self, Problem> {
        let [base, rule] = unit.operations.as_slice() else {
            return Err(scope());
        };
        let Change::Create(fields) = &rule.change else {
            return Err(scope());
        };
        let rule_name = rule.target.name.as_deref().ok_or_else(scope)?;
        let Some(Value::Text(actions)) = fields.get(policy_text::ACTIONS) else {
            return Err(scope());
        };
        let terms = policy_text::parse(policy_text::ACTIONS, actions).map_err(|_| scope())?;
        let [term] = terms.as_slice() else {
            return Err(scope());
        };
        let Some([waf]) = term.settings().get("policy").map(Vec::as_slice) else {
            return Err(scope());
        };
        let draft = Self::bridge(&unit.key, rule_name, waf)?;
        let [Step::Rest { method, path, body }] = unit.steps.as_slice() else {
            return Err(scope());
        };
        if unit.key.kind.path() != "ltm/policy"
            || base.target != unit.key
            || rule.target.parent.as_deref() != Some(&unit.key)
            || rule.target.kind.path() != policy_text::RULE
            || term.flags() != ["asm", "enable"]
            || term.settings().len() != 1
            || method != "POST"
            || path != "/mgmt/tm/ltm/policy"
            || body != &json!({"command":"publish", "name":draft.draft.name})
        {
            return Err(scope());
        }
        Ok(draft)
    }

    fn bridge(published: &ObjectRef, rule: &str, waf: &str) -> Result<Self, Problem> {
        let name = published.name.as_deref().ok_or_else(scope)?;
        let (partition, leaf) = name.rsplit_once('/').ok_or_else(scope)?;
        if !rooted_native_name(name)
            || !rooted_native_name(waf)
            || rule.is_empty()
            || !rule
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(scope());
        }
        let folder = format!("{partition}/Drafts");
        Ok(Self {
            published: published.clone(),
            draft: ObjectRef::new("ltm/policy", &format!("{folder}/{leaf}")),
            folder: ObjectRef::new("sys/folder", &folder),
            rule: rule.to_owned(),
            waf: ObjectRef::new("asm/policy", waf),
        })
    }

    pub(super) fn folder_exists(
        &self,
        call: &Call,
        device: &Device,
        group: &str,
    ) -> Result<bool, Error> {
        self.check_before(call, device, group, false)
    }

    pub(super) fn check_publication(
        &self,
        call: &Call,
        device: &Device,
        group: &str,
    ) -> Result<(), Error> {
        if !self.check_before(call, device, group, true)? {
            return Err(baseline_changed(
                device.authority(),
                "the reviewed draft folder is absent",
            )
            .into());
        }
        Ok(())
    }

    fn check_before(
        &self,
        call: &Call,
        device: &Device,
        group: &str,
        publication: bool,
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
        if !view
            .observation(&self.published)
            .is_some_and(|seen| seen.presence == Presence::Absent)
        {
            return Err(unavailable("the new routing policy is not proven absent").into());
        }
        let draft_matches = view.observation(&self.draft).is_some_and(|seen| {
            if publication {
                self.matches_draft(seen)
            } else {
                seen.presence == Presence::Absent
            }
        });
        if !draft_matches {
            return Err(
                unavailable("the routing draft does not match the reviewed predecessor").into(),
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

    fn matches_draft(&self, draft: &Observation) -> bool {
        let mut rules = draft.parts.values();
        let (Some(rule), None) = (rules.next(), rules.next()) else {
            return false;
        };
        let Some(waf) = self.waf.name.as_deref() else {
            return false;
        };
        let actions = rule.field(policy_text::ACTIONS);
        draft.presence == Presence::Present
            && draft.field("status").value() == Some(&Value::from("draft"))
            && draft.field("strategy").value() == Some(&Value::from("/Common/first-match"))
            && rule.presence == Presence::Present
            && rule.key.kind.path() == policy_text::RULE
            && rule.key.name.as_deref() == Some(self.rule.as_str())
            && rule.field(policy_text::CONDITIONS) == FieldState::Unset
            && matches!(actions.value(), Some(Value::Text(actual))
                if policy_text::same(policy_text::ACTIONS, actual, &format!("asm enable policy {waf}")))
    }

    pub(super) fn publication_delta(&self) -> Result<[DeltaEntry; 2], Problem> {
        let draft = self.draft.name.as_deref().ok_or_else(scope)?;
        let published = self.published.name.as_deref().ok_or_else(scope)?;
        let waf = self.waf.name.as_deref().ok_or_else(scope)?;
        Ok([
            DeltaEntry::waf_policy_draft_removed(draft, &self.rule, waf),
            DeltaEntry::waf_policy_published(published, &self.rule, waf),
        ])
    }

    pub(super) fn consumed(&self) -> [ObjectRef; 2] {
        [
            self.draft.clone(),
            self.draft.clone().part(policy_text::RULE, &self.rule),
        ]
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
        additional_baseline: None,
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
