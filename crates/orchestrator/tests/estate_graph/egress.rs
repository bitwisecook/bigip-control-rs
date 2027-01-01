// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::definitions::{DocumentRole, read_stream};
use bigip_orchestrator::estate::egress::{
    Contract, EgressError, Flow, Pair, PairReading, PeerState, Routing, ThroughPath, Trace,
    Translation,
};

use super::{BTreeMap, MemberIdentity, Time, digest};

#[expect(
    clippy::too_many_lines,
    reason = "the normalisation keeps the intended and observed lab fixture paths visible together"
)]
fn fixture(site: &str) -> (Contract, Routing, [PairReading; 2]) {
    let inventory = read_stream(
        "four-tier-snapshot.yaml",
        include_str!("../../../../docs/design/estate-stdlib/examples/four-tier-snapshot.yaml"),
        &[DocumentRole::Snapshot, DocumentRole::ClaimSet],
    )
    .unwrap();
    let snapshot = &inventory[0].value()["sites"][site];
    let region = if site == "east" { 42 } else { 43 };
    let flow = Flow {
        site: site.into(),
        authority: format!("{site}-l7-1"),
        source: format!("10.{region}.20.21").parse().unwrap(),
        transit: "web-transit".into(),
        destinations: ["192.0.2.21:8080".parse().unwrap()].into(),
        attachment_generation: 19,
    };
    let pairs = [("amber", 20), ("blue", 10)].map(|(colour, priority)| {
        let authority = format!("{site}-{colour}");
        let evidence = &snapshot["authorityEvidence"][&authority];
        let members = snapshot["devices"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, row)| row["authority"] == authority)
            .map(|(name, row)| MemberIdentity {
                name: name.clone(),
                physical_id: row["physicalId"].as_str().unwrap().into(),
                incarnation: row["incarnation"].as_u64().unwrap().to_string(),
                failure_domain: row["hypervisor"].as_str().unwrap().into(),
            })
            .collect();
        Pair {
            site: site.into(),
            authority,
            owner: evidence["owner"].as_str().unwrap().into(),
            generation: 19,
            epoch: evidence["epoch"].as_u64().unwrap(),
            transit: flow.transit.clone(),
            members,
            gateway: evidence["webGateway"].as_str().unwrap().parse().unwrap(),
            origin_source: evidence["snat"].as_str().unwrap().parse().unwrap(),
            priority,
        }
    });
    let routing = Routing {
        flow: flow.clone(),
        candidates: pairs
            .iter()
            .map(|pair| (pair.priority, pair.gateway))
            .collect(),
        active_gateway: Some(pairs[0].gateway),
        direct_fallback: false,
        source_translation: Translation::None,
        auto_last_hop: true,
        fresh_until: Time(20),
    };
    let contract = Contract::freeze(flow.clone(), pairs[0].clone(), pairs[1].clone()).unwrap();
    let observations = pairs.map(|pair| {
        let active = snapshot["authorityEvidence"][&pair.authority]["currentOwner"]
            .as_str()
            .unwrap();
        let current_owner = pair
            .members
            .iter()
            .find(|member| member.name == active)
            .unwrap()
            .clone();
        let peer_states = pair
            .members
            .iter()
            .map(|member| {
                (
                    member.clone(),
                    PeerState {
                        active: *member == current_owner,
                        saved: true,
                        revision: digest(&pair.authority),
                    },
                )
            })
            .collect();
        let paths = flow
            .destinations
            .iter()
            .map(|destination| {
                (
                    *destination,
                    Trace {
                        ingress: flow.transit.clone(),
                        return_transit: flow.transit.clone(),
                        gateway: pair.gateway,
                        return_authority: pair.authority.clone(),
                        upstream_source: flow.source,
                        translated_source: pair.origin_source,
                        original_destination: *destination,
                        return_destination: flow.source,
                        correlated: true,
                    },
                )
            })
            .collect();
        PairReading {
            pair,
            current_owner,
            fresh_until: Time(20),
            peer_states,
            last_hop_effective: true,
            source_allowed: flow.source,
            permitted_destinations: flow.destinations.clone(),
            health: ThroughPath::Passed(paths),
            evidence: digest("bidirectional-trace"),
        }
    });
    (contract, routing, observations)
}

#[test]
fn both_routed_pairs_are_read_and_the_highest_eligible_priority_wins() {
    for site in ["east", "west"] {
        let (contract, mut routing, mut observations) = fixture(site);
        let healthy = contract.verify(&routing, &observations, Time(12)).unwrap();
        assert_eq!(healthy.ready.len(), 2);
        assert_eq!(healthy.selected, format!("{site}-amber"));
        assert!(healthy.fact.object.is_none());
        assert!(matches!(
            contract.verify(&routing, &observations[..1], Time(12)),
            Err(EgressError::Evidence(_))
        ));
        observations[0].health = ThroughPath::Failed(digest("origin-unreachable-by-primary"));
        assert!(matches!(
            contract.verify(&routing, &observations, Time(12)),
            Err(EgressError::Route)
        ));
        routing.active_gateway = Some(observations[1].pair.gateway);
        let fallback = contract.verify(&routing, &observations, Time(12)).unwrap();
        assert_eq!(fallback.selected, format!("{site}-blue"));
        assert_eq!(fallback.fact.predicate, healthy.fact.predicate);
        assert_ne!(fallback.cut, healthy.cut);
        observations[1].health = ThroughPath::Failed(digest("both-down"));
        assert!(matches!(
            contract.verify(&routing, &observations, Time(12)),
            Err(EgressError::Unavailable)
        ));
    }
}

#[test]
fn route_verification_rejects_bad_return_wrong_snat_and_direct_fallback() {
    let (contract, mut routing, observations) = fixture("east");
    routing.direct_fallback = true;
    assert!(matches!(
        contract.verify(&routing, &observations, Time(12)),
        Err(EgressError::Route)
    ));
    routing.direct_fallback = false;
    routing.source_translation = Translation::Automap;
    assert!(matches!(
        contract.verify(&routing, &observations, Time(12)),
        Err(EgressError::Route)
    ));
    routing.source_translation = Translation::None;
    for (return_wrong, source_wrong) in [(true, false), (false, true)] {
        let mut incorrect = observations.clone();
        let ThroughPath::Passed(paths) = &mut incorrect[1].health else {
            panic!("expected a trace");
        };
        let trace = paths.values_mut().next().unwrap();
        if return_wrong {
            trace.return_authority = observations[0].pair.authority.clone();
        }
        if source_wrong {
            trace.translated_source = observations[0].pair.origin_source;
        }
        assert!(
            matches!(contract.verify(&routing, &incorrect, Time(12)), Err(EgressError::ReturnPath(pair)) if pair == "east-blue")
        );
    }
    let mut unknown = observations.clone();
    unknown[1].health = ThroughPath::Unknown;
    assert!(
        matches!(contract.verify(&routing, &unknown, Time(12)), Err(EgressError::Evidence(pair)) if pair == "east-blue")
    );
    let no_received_peer: BTreeMap<_, _> = BTreeMap::new();
    unknown[1].peer_states = no_received_peer;
    assert!(matches!(
        contract.verify(&routing, &unknown, Time(12)),
        Err(EgressError::Evidence(_))
    ));
}
