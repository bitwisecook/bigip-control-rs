// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::definitions::{Document, DocumentRole, read_stream};
use bigip_orchestrator::estate::topology::{
    Address, DeviceDisposition, ListenerKind, Projection, ProjectionError, PublicationRoute,
};
use serde_json::Value;

use super::{
    Authority, AuthorityKind, AuthorityStamp, BTreeMap, BTreeSet, Candidate, Exposure,
    MemberIdentity, Population, Proposal, Qualified, Requirements, Slot, Time, source,
};

fn docs() -> (Vec<Document>, Vec<Document>, Vec<Document>) {
    let mut estates = read_stream(
        "estates.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/estates.yaml"),
        &[DocumentRole::Definition; 3],
    )
    .unwrap();
    estates.extend(
        read_stream(
            "four-tier.yaml",
            include_str!("../../../../docs/design/estate-stdlib/examples/four-tier.yaml"),
            &[DocumentRole::Definition],
        )
        .unwrap(),
    );
    let workloads = read_stream(
        "workloads.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/workloads.yaml"),
        &[DocumentRole::Definition; 3],
    )
    .unwrap();
    let assignments = read_stream(
        "assignment.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/assignment.yaml"),
        &[DocumentRole::Assignment; 32],
    )
    .unwrap();
    (estates, workloads, assignments)
}

fn snapshots() -> Vec<Document> {
    let mut snapshots = read_stream(
        "placements.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/placements.yaml"),
        &[
            DocumentRole::Snapshot,
            DocumentRole::ClaimSet,
            DocumentRole::Snapshot,
            DocumentRole::ClaimSet,
            DocumentRole::Snapshot,
            DocumentRole::ClaimSet,
        ],
    )
    .unwrap();
    snapshots.extend(
        read_stream(
            "four-tier-snapshot.yaml",
            include_str!("../../../../docs/design/estate-stdlib/examples/four-tier-snapshot.yaml"),
            &[DocumentRole::Snapshot, DocumentRole::ClaimSet],
        )
        .unwrap(),
    );
    snapshots
}

fn population(snapshot: &Document) -> Population {
    let mut authorities = BTreeMap::new();
    let value = snapshot.value();
    if let Some(devices) = value["devices"].as_object() {
        let sites = devices
            .values()
            .map(|device| device["site"].as_str().unwrap())
            .collect::<BTreeSet<_>>();
        for site in sites {
            let devices = devices.iter().filter(|(_, device)| device["site"] == site);
            normalise(site, devices, &value["authorities"], &mut authorities);
        }
    } else {
        for (site, spec) in value["sites"].as_object().unwrap() {
            normalise(
                site,
                spec["devices"].as_object().unwrap(),
                &spec["authorityEvidence"],
                &mut authorities,
            );
        }
    }
    Population {
        identity: snapshot.digest(),
        complete: true,
        authorities,
        paths: BTreeMap::new(),
    }
}

fn normalise<'a>(
    site: &str,
    devices: impl IntoIterator<Item = (&'a String, &'a Value)>,
    authority_evidence: &Value,
    authorities: &mut BTreeMap<String, Candidate>,
) {
    let mut members = BTreeMap::<_, BTreeSet<_>>::new();
    let mut roles = BTreeMap::new();
    for (name, device) in devices {
        let key = device["authority"].as_str().unwrap();
        let role = device["role"].as_str().unwrap();
        roles
            .entry(key)
            .or_insert_with(BTreeSet::new)
            .insert(role.into());
        members.entry(key).or_default().insert(MemberIdentity {
            name: name.clone(),
            physical_id: device["physicalId"].as_str().unwrap().into(),
            incarnation: device["incarnation"].as_u64().unwrap().to_string(),
            failure_domain: device["rack"]
                .as_str()
                .or(device["hypervisor"].as_str())
                .unwrap()
                .into(),
        });
    }
    for (name, physical) in members {
        let layout = &authority_evidence[name];
        let members = physical.iter().map(|member| member.name.clone()).collect();
        let writer = layout["writer"]
            .as_str()
            .or_else(|| layout["currentOwner"].as_str())
            .unwrap_or(&physical.first().unwrap().name)
            .to_owned();
        let role = roles.remove(name).unwrap();
        let kind = if role.contains("dns") {
            AuthorityKind::Dns
        } else {
            AuthorityKind::Ltm
        };
        let prior = authorities.insert(
            name.into(),
            Candidate {
                stamp: AuthorityStamp {
                    authority: name.into(),
                    target_generation: 19,
                    writer_epoch: layout["epoch"].as_u64().unwrap_or(1),
                    layout: Authority {
                        kind,
                        writer,
                        members,
                    },
                    physical,
                },
                site: site.into(),
                roles: role,
                exposure: [Exposure::Public, Exposure::Private].into(),
                capabilities: BTreeSet::new(),
                available: BTreeMap::new(),
                valid_until: Time(20),
            },
        );
        assert!(prior.is_none());
    }
}

fn qualify(assignment: &Document, claims: &Document, population: &Population) -> Qualified {
    let mut slots = BTreeMap::new();
    let mut selected = BTreeMap::new();
    for (site, fields) in claims.value()["placements"].as_object().unwrap() {
        assert_eq!(fields["sealed"], true);
        for role in ["web", "private", "ingress", "dns"] {
            let fields = &fields[role];
            let names: Vec<_> = fields.as_array().map_or_else(
                || fields.as_str().into_iter().collect(),
                |values| values.iter().map(|value| value.as_str().unwrap()).collect(),
            );
            for authority in names {
                let stamp = &population.authorities[authority].stamp;
                if selected
                    .values()
                    .any(|other: &AuthorityStamp| other.authority == authority)
                {
                    continue;
                }
                let key = format!("{site}/{role}/{authority}");
                slots.insert(
                    key.clone(),
                    Slot {
                        site: site.clone(),
                        role: role.into(),
                        exposure: Exposure::Public,
                        capabilities: BTreeSet::new(),
                        min_members: 1,
                        spread_group: None,
                        capacity: BTreeMap::new(),
                        source: source("/placements"),
                    },
                );
                selected.insert(key, stamp.clone());
            }
        }
    }
    let assignment = assignment.digest();
    Requirements {
        application: "commerce/shop".into(),
        assignment,
        population: population.identity,
        selection_epoch: 17,
        slots,
        paths: Vec::new(),
    }
    .validate(
        population,
        Proposal {
            assignment,
            population: population.identity,
            selection_epoch: 17,
            selected,
        },
        Time(10),
    )
    .unwrap()
}

fn wire_pin(value: &Value) -> String {
    format!(
        "{}@{}",
        value["id"].as_str().unwrap(),
        value["revision"].as_str().unwrap()
    )
}

#[test]
fn all_twelve_shops_render_the_expected_ports_sites_and_physical_views() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../../docs/design/estate-stdlib/implementation/cases.json"
    ))
    .unwrap();
    let (estates, workloads, assignments) = docs();
    let snapshots = snapshots();
    let mut views = 0;
    for expected in vectors["shapes"].as_array().unwrap() {
        let index = estates
            .iter()
            .position(|doc| wire_pin(doc.value()) == expected["estate"])
            .unwrap();
        let assignment = assignments
            .iter()
            .find(|doc| wire_pin(doc.value()) == expected["assignment"])
            .unwrap();
        let workload = workloads
            .iter()
            .find(|doc| wire_pin(doc.value()) == expected["workload"])
            .unwrap();
        let population = population(&snapshots[index * 2]);
        let selected = qualify(assignment, &snapshots[index * 2 + 1], &population);
        let projection = Projection::render(
            &estates[index],
            workload,
            assignment,
            &population,
            &selected,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", expected["assignment"]));
        views += projection.devices.len();
        for (kind, field) in [
            (ListenerKind::Edge, "edge"),
            (ListenerKind::Handoff, "t2"),
            (ListenerKind::Private, "private"),
        ] {
            assert_eq!(
                projection
                    .listeners
                    .keys()
                    .filter(|key| key.kind == kind)
                    .count() as u64,
                expected[field].as_u64().unwrap(),
                "{} {field}",
                expected["assignment"]
            );
        }
        assert_eq!(
            projection.addresses.len() as u64,
            expected["vips"].as_u64().unwrap()
        );
        assert_eq!(
            projection.devices.len() as u64,
            expected["views"].as_u64().unwrap()
        );
        assert_eq!(
            serde_json::to_value(&projection.public_sites).unwrap(),
            expected["publicSites"]
        );
        check_views(&projection, workload, &population);
    }
    assert_eq!(views, 135);
}

fn check_views(projection: &Projection, workload: &Document, population: &Population) {
    let original = &workload.value()["spec"]["listeners"];
    for listener in projection.listeners.values() {
        let target = &population.authorities[&listener.key.authority];
        let raw = &original[&listener.key.name];
        assert_eq!(target.site, listener.key.site);
        assert_eq!(u64::from(listener.port), raw["port"].as_u64().unwrap());
        assert_eq!(listener.transport, raw["transport"].as_str().unwrap());
        if listener.key.kind == ListenerKind::Private {
            assert_eq!(
                serde_json::to_value(&listener.allow_from)
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(Value::to_string)
                    .collect::<BTreeSet<_>>(),
                raw["allowFrom"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(Value::to_string)
                    .collect()
            );
        }
        if listener.key.kind == ListenerKind::Handoff {
            assert!(
                matches!(&listener.address, Address::MemberLocal(member) if target.stamp.physical.contains(member))
            );
            assert_eq!(
                listener.allow_from,
                ["selected-ingress-attachments".into()].into()
            );
        }
        for member in &target.stamp.physical {
            let view = &projection.devices[&member.physical_id];
            assert!(view.common.contains(&listener.key));
            assert_eq!(view.member, *member);
            let disposition = if member.name == target.stamp.layout.writer {
                DeviceDisposition::Writer
            } else {
                DeviceDisposition::Receiver
            };
            assert_eq!(view.disposition, disposition);
        }
    }
    for view in projection.devices.values() {
        if matches!(
            view.disposition,
            DeviceDisposition::InventoryOnly | DeviceDisposition::External
        ) {
            assert!(view.common.is_empty());
            assert!(view.publication.is_empty());
        }
    }
    for name in &projection.names {
        assert_eq!(
            name.listener,
            if name.view == "public" {
                "web"
            } else {
                &name.listener
            }
        );
        assert!(
            name.answers
                .iter()
                .all(|answer| (answer.kind == ListenerKind::Private)
                    == (name.view == "site-private"))
        );
        if name.view == "site-private" || projection.publication == PublicationRoute::External {
            assert!(name.dns_authorities.is_empty());
        }
    }
}

#[test]
fn another_assignment_cannot_reuse_the_same_qualified_selection() {
    let (estates, workloads, assignments) = docs();
    let mut pair = assignments
        .iter()
        .filter(|doc| doc.value()["id"] == "shop-pair");
    let old = pair.next().unwrap();
    let new = pair.next().unwrap();
    let snapshots = snapshots();
    let population = population(&snapshots[0]);
    let selected = qualify(old, &snapshots[1], &population);
    assert!(matches!(
        Projection::render(&estates[0], &workloads[1], new, &population, &selected),
        Err(ProjectionError::Pin)
    ));
}

#[path = "frontend.rs"]
mod frontend;

#[path = "host_services.rs"]
mod host_services;

#[path = "private_path.rs"]
mod private_path;
