// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The fenced preparation and enablement of one reviewed HTTPS listener.

use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr},
};

use bigip_adaptor::port::{Step, Unit};
use bigip_object::{FieldState, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Change, policy_text};

use crate::{Call, Error, Problem, Read, baseline::ha::DeltaEntry, blocking::Device};

use super::{baseline_changed, group_assignment, policy_flag, rooted_native_name, scope};

const FLOATING_TRAFFIC_GROUP: &str = "/Common/traffic-group-1";

pub(super) fn check_assignment(
    call: &Call,
    device: &Device,
    folder: &Observation,
    group: &str,
) -> Result<(), Error> {
    let require_assignment = |folder: &Observation, field, expected| {
        group_assignment(folder.field(field).value(), expected)
    };
    let inherited_group = folder.field("inherited-devicegroup");
    let inherited_traffic = folder.field("inherited-traffic-group");
    let inherits_group = policy_flag(inherited_group.value(), true);
    let inherits_traffic = policy_flag(inherited_traffic.value(), true);
    let invalid = || {
        baseline_changed(
            device.authority(),
            "the listener requires its qualified device and floating traffic groups",
        )
    };
    if !(inherits_group || policy_flag(inherited_group.value(), false))
        || !(inherits_traffic || policy_flag(inherited_traffic.value(), false))
        || !require_assignment(folder, "device-group", group)
        || !require_assignment(folder, "traffic-group", FLOATING_TRAFFIC_GROUP)
    {
        return Err(invalid().into());
    }
    if inherits_group || inherits_traffic {
        let root = ObjectRef::new("sys/folder", "/");
        let view = device.config_sync_read(&call.fresh(), &Read::key(root.clone()))?;
        let parent = view.observation(&root).ok_or_else(invalid)?;
        if (inherits_group
            && (!policy_flag(parent.field("inherited-devicegroup").value(), false)
                || !require_assignment(parent, "device-group", group)))
            || (inherits_traffic
                && (!policy_flag(parent.field("inherited-traffic-group").value(), false)
                    || !require_assignment(parent, "traffic-group", FLOATING_TRAFFIC_GROUP)))
        {
            return Err(invalid().into());
        }
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct DisabledListener {
    object: ObjectRef,
    address: ObjectRef,
    ip: Ipv4Addr,
    pool: String,
    routing: ObjectRef,
    tls: String,
}

impl DisabledListener {
    pub(super) fn from_unit(unit: &Unit) -> Result<Option<Self>, Problem> {
        if unit.key.kind.path() != "ltm/virtual" {
            return Ok(None);
        }
        let [listener, parts @ ..] = unit.operations.as_slice() else {
            return Err(scope());
        };
        let Change::Create(fields) = &listener.change else {
            return Err(scope());
        };
        let Some(Value::Endpoint(destination)) = fields.get("destination") else {
            return Err(scope());
        };
        let IpAddr::V4(ip) = destination.address.ip else {
            return Err(scope());
        };
        let Some(Value::Text(pool)) = fields.get("default-pool") else {
            return Err(scope());
        };
        if unit.route != "route:rest-part:1+route:rest-object:1+route:rest-part:1"
            || listener.target != unit.key
            || listener.field.is_some()
            || fields.len() != 4
            || fields.get("enabled") != Some(&Value::Flag(false))
            || fields.get("ip-protocol") != Some(&Value::from("tcp"))
            || destination.port != 443
            || destination.address.route_domain.is_some()
            || !rooted_native_name(pool)
            || parts.len() != 5
        {
            return Err(scope());
        }

        let mut routing = None;
        let mut tls = None;
        let mut profiles = BTreeSet::new();
        for part in parts {
            let Change::Create(fields) = &part.change else {
                return Err(scope());
            };
            let name = part.target.name.as_deref().ok_or_else(scope)?;
            if part.target.parent.as_deref() != Some(&unit.key)
                || part.field.is_some()
                || !rooted_native_name(name)
            {
                return Err(scope());
            }
            match part.target.kind.path().as_str() {
                "ltm/virtual/policies" if fields.is_empty() && routing.is_none() => {
                    routing = Some(ObjectRef::new("ltm/policy", name));
                }
                "ltm/virtual/profiles" if fields.is_empty() && profiles.insert(name) => {}
                "ltm/virtual/profiles"
                    if tls.is_none()
                        && fields.len() == 1
                        && fields.get("context") == Some(&Value::from("clientside")) =>
                {
                    tls = Some(name.to_owned());
                }
                _ => return Err(scope()),
            }
        }
        if profiles != BTreeSet::from(["/Common/tcp", "/Common/http", "/Common/websecurity"]) {
            return Err(scope());
        }
        let address = ObjectRef::new(
            "ltm/virtual-address",
            &format!("/{}/{ip}", unit.partition()),
        );
        Ok(Some(Self {
            object: unit.key.clone(),
            address,
            ip,
            pool: pool.to_string(),
            routing: routing.ok_or_else(scope)?,
            tls: tls.ok_or_else(scope)?,
        }))
    }

    pub(super) fn waf(&self, call: &Call, device: &Device) -> Result<String, Error> {
        let unavailable = |message| baseline_changed(device.authority(), message);
        let view = device.config_sync_read(
            &call.fresh(),
            &Read::keys([self.address.clone(), self.routing.clone()]),
        )?;
        if !view
            .observation(&self.address)
            .is_some_and(|address| address.presence == Presence::Absent)
        {
            return Err(unavailable("the generated listener address is not proven absent").into());
        }
        let routing = view
            .observation(&self.routing)
            .ok_or_else(|| unavailable("the reviewed routing policy could not be read"))?;
        if routing.presence != Presence::Present
            || routing.field("status").value() != Some(&Value::from("published"))
            || routing.field("strategy").value() != Some(&Value::from("/Common/first-match"))
        {
            return Err(unavailable(
                "the routing policy is not proven published with first-match strategy",
            )
            .into());
        }
        let mut rules = routing
            .parts
            .values()
            .filter(|rule| rule.key.kind.path() == "ltm/policy/rules");
        let (Some(rule), None) = (rules.next(), rules.next()) else {
            return Err(unavailable("the routing policy must have exactly one rule").into());
        };
        if rule.presence != Presence::Present || rule.field("conditions") != FieldState::Unset {
            return Err(unavailable("the routing rule must be an unconditional match").into());
        }
        let unexpected_action =
            || unavailable("the routing rule must have one exact ASM enable action");
        let actions = rule.field("actions");
        let Some(Value::Text(action)) = actions.value() else {
            return Err(unexpected_action().into());
        };
        let terms =
            policy_text::parse(policy_text::ACTIONS, action).map_err(|_| unexpected_action())?;
        let [term] = terms.as_slice() else {
            return Err(unexpected_action().into());
        };
        let Some([waf]) = term.settings().get("policy").map(Vec::as_slice) else {
            return Err(unexpected_action().into());
        };
        if term.flags() != ["asm", "enable"]
            || term.settings().len() != 1
            || !rooted_native_name(waf)
        {
            return Err(unexpected_action().into());
        }
        let key = ObjectRef::new("asm/policy", waf);
        let view = device.config_sync_read(&call.fresh(), &Read::key(key.clone()))?;
        if !view.observation(&key).is_some_and(|policy| {
            policy.presence == Presence::Present
                && policy.field("active").value() == Some(&Value::Flag(true))
        }) {
            return Err(unavailable(
                "the routing rule references a WAF policy without proven activation",
            )
            .into());
        }
        Ok(waf.to_owned())
    }

    pub(super) fn delta(&self, waf: &str) -> Result<[DeltaEntry; 2], Problem> {
        let profile = asm_profile(waf)?;
        let listener = self.object.name.as_deref().ok_or_else(scope)?;
        let address = self.address.name.as_deref().ok_or_else(scope)?;
        let routing = self.routing.name.as_deref().ok_or_else(scope)?;
        Ok([
            DeltaEntry::disabled_https_listener_created(
                listener, self.ip, &self.pool, routing, &self.tls, &profile,
            ),
            DeltaEntry::floating_listener_address_created(address, self.ip, FLOATING_TRAFFIC_GROUP),
        ])
    }

    pub(super) fn hidden_changes(&self, waf: &str) -> Result<[ObjectRef; 2], Problem> {
        Ok([
            self.address.clone(),
            self.object
                .clone()
                .part("ltm/virtual/profiles", &asm_profile(waf)?),
        ])
    }
}

#[derive(Debug)]
pub(super) struct ListenerActivation {
    object: ObjectRef,
}

impl ListenerActivation {
    pub(super) fn from_unit(unit: &Unit) -> Result<Self, Problem> {
        let [change] = unit.operations.as_slice() else {
            return Err(scope());
        };
        let [Step::Rest { method, path, body }] = unit.steps.as_slice() else {
            return Err(scope());
        };
        let name = unit.key.name.as_deref().ok_or_else(scope)?;
        if unit.key.kind.path() != "ltm/virtual"
            || !rooted_native_name(name)
            || unit.route != "route:rest-object:1"
            || change.target != unit.key
            || change.field.as_deref() != Some("enabled")
            || change.change != Change::Set(Value::Flag(true))
            || change.inverse != Change::Set(Value::Flag(false))
            || method != "PATCH"
            || *path != format!("/mgmt/tm/ltm/virtual/{}", name.replace('/', "~"))
            || *body != serde_json::json!({"enabled": true})
        {
            return Err(scope());
        }
        Ok(Self {
            object: unit.key.clone(),
        })
    }

    pub(super) fn delta(&self) -> Result<DeltaEntry, Problem> {
        let name = self.object.name.as_deref().ok_or_else(scope)?;
        Ok(DeltaEntry::https_listener_enabled(name))
    }

    pub(super) fn check_disabled(&self, call: &Call, device: &Device) -> Result<(), Error> {
        let view = device.config_sync_read(&call.fresh(), &Read::key(self.object.clone()))?;
        if !view.observation(&self.object).is_some_and(|listener| {
            listener.presence == Presence::Present
                && listener.field("enabled").value() == Some(&Value::Flag(false))
        }) {
            return Err(baseline_changed(
                device.authority(),
                "the reviewed listener is no longer disabled",
            )
            .into());
        }
        Ok(())
    }
}

fn asm_profile(waf: &str) -> Result<String, Problem> {
    let (folder, leaf) = waf
        .rsplit_once('/')
        .filter(|_| rooted_native_name(waf))
        .ok_or_else(scope)?;
    Ok(format!("{folder}/ASM_{leaf}"))
}

#[cfg(test)]
#[test]
fn a_disabled_listener_binds_the_generated_address_and_asm_attachment() {
    use bigip_adaptor::port::Guarantee;
    use bigip_planner::Operation;

    let key = ObjectRef::new("ltm/virtual", "/Test/shop");
    let create = |target, fields| Operation {
        target,
        field: None,
        change: Change::Create(fields),
        inverse: Change::Delete,
    };
    let part = |kind, name| key.clone().part(kind, name);
    let profile = |name| part("ltm/virtual/profiles", name);
    let mut unit = Unit {
        key: key.clone(),
        route: "route:rest-part:1+route:rest-object:1+route:rest-part:1".into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: None,
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: String::new(),
        guard: Vec::new(),
        joined: Vec::new(),
        steps: Vec::new(),
        footprint: Vec::new(),
        expect: Vec::new(),
        needs: Vec::new(),
        operations: vec![
            create(
                key.clone(),
                [
                    ("default-pool".into(), Value::from("/Test/pool")),
                    (
                        "destination".into(),
                        Value::Endpoint("192.0.2.66:443".parse().unwrap()),
                    ),
                    ("enabled".into(), Value::Flag(false)),
                    ("ip-protocol".into(), Value::from("tcp")),
                ]
                .into(),
            ),
            create(part("ltm/virtual/policies", "/Test/route"), [].into()),
            create(profile("/Common/tcp"), [].into()),
            create(profile("/Common/http"), [].into()),
            create(profile("/Common/websecurity"), [].into()),
            create(
                profile("/Test/tls"),
                [("context".into(), Value::from("clientside"))].into(),
            ),
        ],
    };
    let listener = DisabledListener::from_unit(&unit).unwrap().unwrap();
    assert_eq!(
        listener.hidden_changes("/Test/waf").unwrap(),
        [
            ObjectRef::new("ltm/virtual-address", "/Test/192.0.2.66"),
            profile("/Test/ASM_waf"),
        ]
    );
    assert_ne!(
        listener.delta("/Test/waf").unwrap(),
        listener.delta("/Test/other-waf").unwrap(),
    );
    unit.operations[4].target = profile("/Test/custom-websecurity");
    assert!(DisabledListener::from_unit(&unit).is_err());
    unit.operations[4].target = profile("/Common/websecurity");
    let Change::Create(fields) = &mut unit.operations[0].change else {
        unreachable!();
    };
    fields.insert("enabled".into(), Value::Flag(true));
    assert!(DisabledListener::from_unit(&unit).is_err());
}

#[cfg(test)]
#[test]
fn a_listener_activation_qualifies_only_an_exact_disabled_to_enabled_rest_patch() {
    use std::collections::BTreeMap;

    use bigip_object::Provenance;
    use bigip_planner::{Edit, FieldPath};

    let key = ObjectRef::new("ltm/virtual", "/Test/shop");
    let mut before = Observation::present(
        "lab",
        key.clone(),
        Provenance {
            source: "rest".into(),
            revision: Some(11),
            complete: true,
        },
    );
    before
        .fields
        .insert("enabled".into(), FieldState::explicit(Value::Flag(false)));
    let preview = bigip_adaptor::appliance::preview(
        &BTreeMap::from([(key.clone(), before)]),
        &[Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["enabled"]),
            value: Value::Flag(true),
        }],
        None,
    );
    let [unit] = preview.units_for_execution() else {
        panic!(
            "expected one bounded activation, found {:?}",
            preview.blockers
        );
    };
    let binding = ListenerActivation::from_unit(unit).unwrap();
    assert_eq!(
        binding.delta().unwrap(),
        DeltaEntry::https_listener_enabled("/Test/shop")
    );
    let mut redirected = unit.clone();
    let Step::Rest { path, .. } = &mut redirected.steps[0] else {
        panic!("expected REST patch")
    };
    *path = "/mgmt/tm/ltm/virtual/~Test~another".into();
    assert!(ListenerActivation::from_unit(&redirected).is_err());
    let mut other_predecessor = unit.clone();
    other_predecessor.operations[0].inverse = Change::Set(Value::Flag(true));
    assert!(ListenerActivation::from_unit(&other_predecessor).is_err());
}
