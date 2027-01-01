// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::placement::qualification::AuthorityStamp;
use bigip_orchestrator::estate::{
    graph::{Declaration, Footprint, Output, Pack, Unsupported},
    history::Progress,
    publication::{
        Delta, Grant, Key, Kind, Proposal, Readback, Record,
        executor::{
            AUTHORITATIVE_RRSET, Current, DnsExecutor, Operation, Provider, Receipt, Status,
        },
        qualify,
    },
};

use super::{
    Action, Arc, BTreeMap, BTreeSet, Call, Class, Contract, Delivery, Desired, Digest, DriverMode,
    Error, Expectation, Facet, Graph, Memory, Mutex, Problem, ProblemClass, SessionError, Time,
    accepted, admit, digest, fixture, json, limits, placement, session, source,
};
use crate::ValueType;

struct PackForDns<'a>(&'a bigip_orchestrator::estate::publication::executor::Review);

impl Pack for PackForDns<'_> {
    fn pin(&self) -> &'static str {
        "conditional-dns-fixture@1"
    }
    fn footprint(
        &self,
        unit: &Declaration,
        _: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        self.0.footprint(unit)
    }
}

struct ProviderState {
    records: Readback,
    submits: Vec<Digest>,
    reads: Vec<Digest>,
    actual_attempt: Option<Digest>,
}

#[derive(Clone)]
struct Zone(Arc<Mutex<ProviderState>>);

impl Provider for Zone {
    fn current(&mut self, _: &Call, key: &Key) -> Result<Current, Error> {
        let records = self.0.lock().unwrap().records.clone();
        assert_eq!(&records.key, key);
        Ok(Current {
            authority: "external-dns".into(),
            generation: 1,
            epoch: 5,
            now: Time(12),
            facts: BTreeSet::new(),
            records,
        })
    }

    fn apply(&mut self, _: &Call, op: &Operation<'_>) -> Result<Receipt, Error> {
        let mut zone = self.0.lock().unwrap();
        op.change.precondition(&zone.records, Time(12)).unwrap();
        zone.submits.push(op.attempt.id);
        zone.actual_attempt = Some(op.attempt.id);
        let Delta::Replace { values, ttl } = &op.change.delta else {
            panic!("expected a whole owned A set");
        };
        zone.records.values = values
            .iter()
            .map(|value| (value.clone(), op.change.owner))
            .collect();
        zone.records.ttl = Some(*ttl);
        zone.records.revision = "101".into();
        Err(Problem::new(
            ProblemClass::Unavailable,
            "bigip.commit.unknown",
            "lost DNS reply",
        )
        .delivered(Delivery::MaybeDelivered)
        .into())
    }

    fn inspect(&mut self, _: &Call, op: &Operation<'_>) -> Result<Receipt, Error> {
        let mut zone = self.0.lock().unwrap();
        zone.reads.push(op.attempt.id);
        let status = if zone.actual_attempt == Some(op.attempt.id) {
            Status::Applied {
                actual: Box::new(zone.records.clone()),
                now: Time(14),
            }
        } else {
            Status::Unknown
        };
        Ok(Receipt {
            attempt: op.attempt.id,
            route: op.change.route,
            material: op.material,
            proof: digest("authoritative-fixture-proof"),
            task: None,
            status,
        })
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "retains the original scoped provider state through loss, restart and inspection"
)]
fn authoritative_dns_dispatch_reopens_the_original_effect_without_resending() {
    let mut program = fixture();
    program
        .declarations
        .retain(|declaration| declaration.class == Class::Publication);
    program.relationships.clear();
    program.joins.clear();
    let unit = &mut program.declarations[0];
    unit.dependencies.clear();
    unit.outputs.insert(
        AUTHORITATIVE_RRSET.into(),
        Output {
            kind: ValueType::Text,
            required: true,
        },
    );
    let key = Key {
        zone: "example.com.".into(),
        view: "public".into(),
        name: "shop.example.com.".into(),
        kind: Kind::A,
    };
    let route = digest("dns-binding@1");
    let owner = digest("dns-owner");
    let before = Readback {
        key: key.clone(),
        route,
        scope_epoch: 5,
        delegation: digest("delegation"),
        revision: "100".into(),
        authoritative: true,
        complete: true,
        valid_until: Time(30),
        ttl: None,
        values: BTreeMap::new(),
    };
    let grant = Grant {
        principal: "commerce".into(),
        route,
        owner,
        keys: [key].into(),
        allow_rrset: true,
        allow_challenge: false,
        until: Time(40),
    };
    let Proposal::Change(change) = qualify(
        "commerce",
        &grant,
        &before,
        Delta::Replace {
            values: [Record::A("203.0.113.20".parse().unwrap())].into(),
            ttl: 60,
        },
        Time(12),
    )
    .unwrap() else {
        panic!("expected a prospective publication");
    };
    let review = || {
        bigip_orchestrator::estate::publication::executor::Review::new(
            *change.clone(),
            grant.clone(),
        )
        .unwrap()
    };
    let graph = Graph::compile(
        &program,
        &placement("public", "web"),
        Some(&PackForDns(&review())),
    )
    .unwrap();
    let contract = Contract::freeze(
        &graph,
        [Expectation {
            unit: "dns".into(),
            facet: Facet::Publication,
            name: AUTHORITATIVE_RRSET.into(),
            field: "/address".into(),
            wanted: Desired::Common(json!("203.0.113.20")),
            source_instance: "authoritative".into(),
            max_age_seconds: 10,
            source: source("/contract/dns"),
        }],
        [],
    )
    .unwrap();
    let memory = Memory::default();
    let mut runner = session(memory.clone(), "operator", 11);
    let cursor = admit(&mut runner, DriverMode::Direct, &graph, &contract);
    let zone = Zone(Arc::new(Mutex::new(ProviderState {
        records: before,
        submits: Vec::new(),
        reads: Vec::new(),
        actual_attempt: None,
    })));
    let mut executor = DnsExecutor::open(zone.clone(), &graph, "dns", review()).unwrap();
    let call = Call::new();
    assert!(matches!(
        runner.continue_deployment(cursor, limits(), 2, &call, &mut executor),
        Err(SessionError::Execution(_))
    ));
    let operation = *runner
        .inspect(cursor.run)
        .unwrap()
        .work
        .keys()
        .next()
        .unwrap();
    let actual = zone.0.lock().unwrap().actual_attempt.take();
    let mut reopened = session(memory, "operator", 14);
    let cursor = reopened.accept(&accepted(), DriverMode::Direct).unwrap();
    let mut executor = DnsExecutor::open(zone.clone(), &graph, "dns", review()).unwrap();
    let cursor = reopened
        .inspect_attempt(cursor, operation, &call, &mut executor)
        .unwrap();
    assert!(matches!(
        reopened.inspect(cursor.run).unwrap().work[&operation].progress,
        Progress::Outstanding { .. }
    ));
    zone.0.lock().unwrap().actual_attempt = actual;
    let cursor = reopened
        .inspect_attempt(cursor, operation, &call, &mut executor)
        .unwrap();
    assert_eq!(
        reopened.advance(cursor, &limits()).unwrap().action,
        Some(Action::Settle)
    );
    let zone = zone.0.lock().unwrap();
    assert_eq!(zone.submits.len(), 1);
    assert_eq!(zone.reads, [zone.submits[0], zone.submits[0]]);
}
