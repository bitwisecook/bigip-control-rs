// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::{
    frontend::{Attachment, Deployment, Join, JoinError, JoinState, Membership, Reading, Socket},
    topology::ListenerKey,
};

use super::{
    BTreeMap, BTreeSet, ListenerKind, Projection, Time, Value, docs, population, qualify, snapshots,
};
use crate::{digest, source};

fn prefix(site: &str) -> &'static str {
    if site == "east" {
        "10.42.8.0/24"
    } else {
        "10.43.8.0/24"
    }
}

pub(super) fn routed() -> (Projection, BTreeMap<ListenerKey, Attachment>) {
    let (estates, workloads, assignments) = docs();
    let snapshots = snapshots();
    let assignment = assignments
        .iter()
        .find(|doc| doc.value()["id"] == "shop-four-tier" && doc.value()["revision"] == "7")
        .unwrap();
    let population = population(&snapshots[6]);
    let selected = qualify(assignment, &snapshots[7], &population);
    let projection = Projection::render(
        &estates[3],
        &workloads[0],
        assignment,
        &population,
        &selected,
    )
    .unwrap();
    let attachments = projection
        .listeners
        .keys()
        .filter(|key| key.kind == ListenerKind::Handoff)
        .map(|key| {
            let subnet = if key.site == "east" {
                "10.42.8"
            } else {
                "10.43.8"
            };
            let octet = if key.authority.ends_with('1') { 21 } else { 22 };
            (
                key.clone(),
                Attachment {
                    space: format!("{}/handoff", key.site),
                    prefix: prefix(&key.site).parse().unwrap(),
                    generation: 19,
                    cohort: digest("routed-shop#1"),
                    selection_epoch: 17,
                    ipv6: false,
                    approved: Some(format!("{subnet}.{octet}").parse().unwrap()),
                },
            )
        })
        .collect();
    (projection, attachments)
}

pub(super) fn membership(kind: &str) -> Membership {
    let mut groups = BTreeMap::from([("east".into(), "east".into())]);
    if kind != "missing" {
        groups.insert(
            "west".into(),
            if kind == "split" {
                "west".into()
            } else {
                "east".into()
            },
        );
    }
    Membership {
        revision: digest(kind),
        complete: true,
        by_site: groups,
    }
}

pub(super) fn readings(
    attachments: &BTreeMap<ListenerKey, Attachment>,
    deployment: &str,
    values: &str,
) -> Vec<Reading> {
    attachments
        .iter()
        .zip(deployment.bytes())
        .map(|((key, scope), bit)| {
            let index = usize::from(key.site == "west");
            Reading {
                producer: key.clone(),
                deployment: if bit == b'1' {
                    Deployment::Succeeded(digest(&key.authority))
                } else {
                    Deployment::Pending
                },
                valid_until: Time(20),
                value: (values.as_bytes()[index] == b'1').then(|| Socket {
                    endpoint: (scope.approved.unwrap(), 443).into(),
                    space: scope.space.clone(),
                    attachment_generation: scope.generation,
                    cohort: scope.cohort,
                    selection_epoch: scope.selection_epoch,
                    transport: "tcp".into(),
                    authority: key.authority.clone(),
                    attachment_evidence: digest("scoped-socket"),
                }),
            }
        })
        .collect()
}

#[test]
fn all_group_vectors_offer_only_the_expected_ingress_sites() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../../docs/design/estate-stdlib/implementation/cases.json"
    ))
    .unwrap();
    let (projection, attachments) = routed();
    for vector in vectors["joins"].as_array().unwrap() {
        let relations = membership(vector["group"].as_str().unwrap());
        let all = readings(
            &attachments,
            vector["t2"].as_str().unwrap(),
            vector["sockets"].as_str().unwrap(),
        );
        let mut offer = Vec::new();
        let ingress = projection
            .listeners
            .keys()
            .filter(|key| key.kind == ListenerKind::Edge);
        for (index, key) in ingress.enumerate() {
            if vector["t1"].as_str().unwrap().as_bytes()[index] == b'1' {
                continue;
            }
            let join = Join::freeze(&projection, key, &relations, &attachments);
            let Ok(join) = join else {
                assert_eq!(vector["group"], "missing");
                continue;
            };
            let scoped: Vec<_> = all
                .iter()
                .filter(|row| join.group.contains(&row.producer))
                .cloned()
                .collect();
            if let JoinState::Ready(values) = join.evaluate(&scoped, Time(12)).unwrap() {
                assert_eq!(values.len(), 2);
                assert!(values.keys().all(|member| member.site == key.site));
                offer.push(if key.site == "east" { "E" } else { "W" });
            }
        }
        assert_eq!(
            serde_json::to_value(offer).unwrap(),
            vector["offer"],
            "{}",
            vector["id"]
        );
    }
}

#[test]
fn scope_changes_and_late_socket_revisions_cannot_use_an_old_approval() {
    let (projection, mut attachments) = routed();
    let ingress = projection
        .listeners
        .keys()
        .find(|key| key.kind == ListenerKind::Edge && key.site == "west")
        .unwrap();
    let common = membership("common");
    let join = Join::freeze(&projection, ingress, &common, &attachments).unwrap();
    let mut rows = readings(&attachments, "1111", "11");
    let west = rows
        .iter()
        .position(|row| row.producer.site == "west")
        .unwrap();
    let original = rows[west].value.as_ref().unwrap().clone();
    for bad in [
        Socket {
            endpoint: "10.42.8.21:443".parse().unwrap(),
            ..original.clone()
        },
        Socket {
            endpoint: "10.43.8.21:444".parse().unwrap(),
            ..original.clone()
        },
        Socket {
            attachment_generation: 20,
            ..original.clone()
        },
    ] {
        rows[west].value = Some(bad);
        assert!(
            matches!(join.evaluate(&rows, Time(12)), Err(JoinError::Scope(key)) if key.as_ref() == &rows[west].producer)
        );
    }
    rows[west].value = Some(original.clone());
    rows[west + 1].value.as_mut().unwrap().endpoint = original.endpoint;
    assert!(matches!(
        join.evaluate(&rows, Time(12)),
        Err(JoinError::Duplicate(_))
    ));
    rows[west + 1].value.as_mut().unwrap().endpoint = "10.43.8.22:443".parse().unwrap();
    rows[west].deployment = Deployment::Failed;
    assert!(
        matches!(join.evaluate(&rows, Time(12)).unwrap(), JoinState::FailedDeployment(failed) if failed == BTreeSet::from([rows[west].producer.clone()]))
    );
    rows[west].deployment = Deployment::Succeeded(digest("terminal-original"));
    rows[west].valid_until = Time(12);
    assert!(matches!(
        join.evaluate(&rows, Time(12)).unwrap(),
        JoinState::WaitingDeployment(_)
    ));
    rows[west].valid_until = Time(20);
    attachments.get_mut(&rows[west].producer).unwrap().approved = None;
    let unapproved = Join::freeze(&projection, ingress, &common, &attachments).unwrap();
    assert_ne!(unapproved.material, join.material);
    assert!(
        matches!(unapproved.evaluate(&rows, Time(12)).unwrap(), JoinState::NeedsSuccessor { sockets, .. } if sockets.len() == 2)
    );
    attachments
        .get_mut(&rows[west].producer)
        .unwrap()
        .generation += 1;
    let updated = Join::freeze(&projection, ingress, &common, &attachments).unwrap();
    assert_ne!(updated.material, unapproved.material);
    assert!(matches!(
        updated.evaluate(&rows, Time(12)),
        Err(JoinError::Scope(_))
    ));
    let names = projection
        .listeners
        .keys()
        .map(|key| (key.clone(), format!("{}/{}", key.authority, key.name)))
        .collect();
    let edges = join.graph_edges(&names, &source("/paths/public")).unwrap();
    assert_eq!(edges.deployments.members.len(), 4);
    assert_eq!(edges.local_outputs.len(), 2);
}
