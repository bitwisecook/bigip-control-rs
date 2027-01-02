// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    Call, Error,
    application::native::{
        NativeEvidence, NativeExecutor, NativeReceipt, ReviewedNativeStage, Workload,
    },
    blocking::{Adaptor, Providers, RunStatus},
    driver::rest::RestDriver,
    estate::{
        consistency::{Contract, Cut, Member, Reading},
        decision::{Limits, State},
        history::{Accept, ConditionalStore, History, HistoryError, StorageError},
        inventory::{Coverage, Time},
        session::{
            Access, Approval, Authorizer, Comparison, DirectPlan, RoutedExecutor, Session,
            SessionError,
        },
    },
    transport::Connection,
};
use bigip_transport_fixture::Device as Fixture;

use super::{
    AuthorityStamp, BTreeMap, BTreeSet, Class, Declaration, Desired, Digest, EstatePreview,
    Expectation, Facet, Footprint, NativeStage, NativeStageInput, Pack, Placement, Program, Target,
    Unit, Unsupported, digest, json, location, selected_pair,
};

#[derive(Default)]
struct Memory(Option<Vec<u8>>);

impl ConditionalStore for Memory {
    fn read(&mut self) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.clone())
    }
    fn compare_and_commit(
        &mut self,
        prior: Option<&[u8]>,
        image: &[u8],
    ) -> Result<bool, StorageError> {
        if self.0.as_deref() != prior {
            return Ok(false);
        }
        self.0 = Some(image.to_vec());
        Ok(true)
    }
}

struct Owner;

impl Authorizer for Owner {
    fn allows(&self, principal: &str, _: Access) -> bool {
        principal == "commerce"
    }
    fn now(&self) -> u64 {
        100
    }
}

struct PairEvidence {
    peers: BTreeMap<String, Fixture>,
    desired: Digest,
}

impl NativeEvidence for PairEvidence {
    fn current(
        &mut self,
        _: &Call,
        authority: &AuthorityStamp,
    ) -> Result<(AuthorityStamp, Digest, BTreeSet<Digest>), Error> {
        Ok((
            authority.clone(),
            digest("fixture-selected-writer"),
            BTreeSet::new(),
        ))
    }

    fn verify(
        &mut self,
        _: &Call,
        authority: &AuthorityStamp,
        _: &Workload,
        status: &RunStatus,
    ) -> Result<NativeReceipt, Error> {
        assert_eq!(status.attempts, 1);
        assert_eq!(status.state, "committed");
        Ok(NativeReceipt {
            members: authority
                .physical
                .iter()
                .map(|member| {
                    (
                        format!("{}#{}", member.physical_id, member.incarnation),
                        digest(&member.name),
                    )
                })
                .collect(),
            outputs: BTreeMap::new(),
        })
    }

    fn comparison(
        &mut self,
        _: &Call,
        _: Digest,
        contract: &Contract,
    ) -> Result<Option<Comparison>, Error> {
        let cut = Cut {
            graph: contract.graph(),
            accepted: self.desired,
            fence: digest("fixture-pair-observation"),
            opened: Time(100),
            closed: Time(100),
        };
        let readings = contract
            .obligations()
            .map(|key| {
                let Member::Physical { identity, .. } = &key.subject.member else {
                    panic!("expected a physical appliance");
                };
                let pool = self.peers[identity].state().pools["/P/shop"].mode.clone();
                Reading {
                    key: key.clone(),
                    cut: cut.fence,
                    source: "fixture-peer-state".into(),
                    evidence: format!("fixture:{key:?}"),
                    observed: Time(100),
                    current_until: Time(110),
                    coverage: Coverage::Complete,
                    value: json!({"pool": pool}),
                }
            })
            .collect();
        Ok(Some(Comparison { cut, readings }))
    }
}

struct PackForPool<'a>(&'a ReviewedNativeStage);

impl Pack for PackForPool<'_> {
    fn pin(&self) -> &'static str {
        "estate-pool-fixture@1"
    }
    fn footprint(
        &self,
        unit: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        self.0.footprint(unit, authority)
    }
}

fn preview(
    review: &ReviewedNativeStage,
    selected: &bigip_control::estate::qualification::Qualified,
) -> EstatePreview {
    let source = location("/spec/backends/website");
    let program = Program {
        assignment: selected.proposal().assignment,
        incarnation: "1".into(),
        relationships: Vec::new(),
        joins: Vec::new(),
        facts: BTreeMap::new(),
        declarations: vec![Declaration {
            name: "origin-pool".into(),
            owner: "commerce".into(),
            component: "pool".into(),
            purpose: "shop-pair-origin".into(),
            dimensions: BTreeMap::new(),
            target: Target::Device {
                slot: "pair".into(),
            },
            class: Class::Service,
            outputs: BTreeMap::new(),
            inputs: BTreeMap::new(),
            dependencies: Vec::new(),
            source: source.clone(),
        }],
        shared_closure_resolved: true,
        source: source.clone(),
    };
    let expectations = [
        (Facet::Running, "configuration"),
        (Facet::Active, "effective-attachment"),
        (Facet::Saved, "configuration"),
    ]
    .map(|(facet, name)| Expectation {
        unit: "origin-pool".into(),
        facet,
        name: name.into(),
        field: "/pool".into(),
        wanted: Desired::Common(json!("round-robin")),
        source_instance: "fixture-peer-state".into(),
        max_age_seconds: 10,
        source: source.clone(),
    });
    EstatePreview::build(
        &program,
        selected,
        Some(&PackForPool(review)),
        expectations,
        [],
    )
    .unwrap()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise approval, native submission, CARS refusal and settlement in order"
)]
fn direct_session_uses_the_reviewed_native_path_only_after_approval() {
    let selected = selected_pair();
    let stamp = &selected.proposal().selected["pair"];
    let placement = Placement {
        application: "commerce/shop".into(),
        roles: BTreeMap::from([(
            "edge".into(),
            vec![Unit {
                name: "east-pair".into(),
                devices: stamp.layout.members.iter().cloned().collect(),
                folder: Some("/P".into()),
                ..Unit::default()
            }],
        )]),
        authorities: BTreeMap::from([(stamp.authority.clone(), stamp.layout.clone())]),
        ..Placement::default()
    };
    let authorities = BTreeMap::from([(
        "edge".into(),
        BTreeMap::from([("east-pair".into(), stamp.authority.clone())]),
    )]);
    let stage = || {
        NativeStage::compile(&NativeStageInput { name: "origin-pool", slot: "pair", definition: digest("shop@1"),
        document: "version: 1\napplication: commerce/shop\nowner: commerce\ncomponents:\n  pool: {kind: ltm/pool, role: edge, name: /P/shop, spec: {load-balancing-mode: round-robin}}\n",
        supplies: &BTreeMap::new(), placement: &placement, qualified: &selected, authorities: &authorities }).unwrap()
    };
    let fixture = Fixture::with_pool("/P/shared", &[]);
    let adaptor = Adaptor::open(
        [
            (
                "east-edge-a",
                RestDriver::new(Connection::exchange(fixture.clone())),
            ),
            (
                "east-edge",
                RestDriver::new(Connection::exchange(Fixture::with_pool("/P/shared", &[]))),
            ),
        ],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let group_alias = adaptor.device("east-edge").unwrap();
    let error = ReviewedNativeStage::preview(stage(), &group_alias, &call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.preview.path");
    let writer = adaptor.device("east-edge-a").unwrap();
    let desired = stage();
    assert!(writer.workload(desired.workload(), None).is_err());
    let review = ReviewedNativeStage::preview(desired, &writer, &call).unwrap();
    let compiled = preview(&review, &selected);
    let mut corrupted = review.stored().clone();
    corrupted["preview"]["units"][0]["fence"] = "other".into();
    assert_eq!(
        ReviewedNativeStage::reopen(stage(), &writer, &corrupted)
            .unwrap_err()
            .problem()
            .code,
        "bigip.preview.digest"
    );
    let review = ReviewedNativeStage::reopen(stage(), &writer, review.stored()).unwrap();
    let fence = compiled.graph().units()["origin-pool"]
        .footprint
        .changes
        .iter()
        .find(|change| change.is("ltm/data-group/internal"))
        .unwrap()
        .object
        .name
        .as_deref()
        .unwrap();
    assert!(fence.starts_with("/P/bigip_fence_"));
    let receiving_peer = Fixture::with_pool("/P/shop", &[]);
    receiving_peer
        .state()
        .pools
        .get_mut("/P/shop")
        .unwrap()
        .mode = "ratio-member".into();
    let mut executor = NativeExecutor::open(
        adaptor,
        PairEvidence {
            peers: [
                ("vm-a".into(), fixture.clone()),
                ("vm-b".into(), receiving_peer.clone()),
            ]
            .into(),
            desired: selected.proposal().assignment,
        },
    );
    executor
        .register(compiled.graph(), "origin-pool", review)
        .unwrap();
    let interrupted = bigip_control::estate::decision::Candidate::from_contract(
        digest("interrupted-before-native-admission"),
        compiled.graph(),
        compiled.contract(),
        BTreeSet::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let exact = interrupted.digest();
    let admission = interrupted
        .admit(exact, digest("interrupted-approval"), 110)
        .unwrap();
    let (&operation, work) = admission.work.iter().next().unwrap();
    let attempt = bigip_control::estate::history::Attempt {
        operation,
        id: digest("interrupted-attempt"),
        worker: "fixture-writer".into(),
        worker_epoch: 1,
        qualification: digest("original-qualification"),
        target_generation: work.target_generation,
        writer_epoch: work.writer_epoch,
    };
    let inspected = bigip_control::estate::session::Executor::inspect(
        &mut executor,
        &call,
        work,
        &attempt,
        None,
    )
    .unwrap();
    assert_eq!(
        inspected.outcome,
        bigip_control::estate::history::Outcome::Refused
    );
    assert!(
        !fixture
            .state()
            .log
            .iter()
            .any(|(method, _)| method != "GET")
    );
    let mut routes = RoutedExecutor::new(compiled.graph());
    routes.bind(&["origin-pool"], &mut executor).unwrap();
    routes.use_comparison("origin-pool").unwrap();
    let mut session = Session::open(
        "commerce".into(),
        Owner,
        History::open("east".into(), Memory::default()).unwrap(),
    );
    let request = Accept {
        deployment: digest("commerce/shop"),
        request: digest("try-shop-one"),
        expected_head: None,
        revision: "1".into(),
        desired: selected.proposal().assignment,
    };
    let plan = DirectPlan {
        request: &request,
        graph: compiled.graph(),
        contract: compiled.contract(),
        shared_projections: BTreeSet::new(),
        values: &BTreeMap::new(),
    };
    let limits = Limits {
        now: 0,
        deadline: 120,
        transitions_left: 8,
        pause_dispatch: false,
        allow_inspection: true,
        worker: Some("fixture-writer".into()),
        facts: BTreeSet::new(),
    };
    let first = session
        .plan_and_deploy(&plan, limits.clone(), 2, &call, &mut routes, |_| {
            Approval::Deferred
        })
        .unwrap();
    assert_eq!(first.decision.state, State::NeedsApproval);
    assert!(!fixture.state().pools.contains_key("/P/shop"));
    assert_eq!(fixture.state().commits, 0);
    let mismatched =
        session.plan_and_deploy(&plan, limits.clone(), 3, &call, &mut routes, |candidate| {
            assert_eq!(Some(candidate), first.decision.candidate);
            Approval::Granted {
                evidence: digest("pool-approval"),
                valid_until: 110,
            }
        });
    assert!(matches!(
        mismatched,
        Err(SessionError::History(HistoryError::Ineligible))
    ));
    assert!(
        session
            .inspect(first.cursor.run)
            .unwrap()
            .settlement
            .is_none()
    );
    assert_eq!(fixture.state().commits, 1);
    receiving_peer
        .state()
        .pools
        .get_mut("/P/shop")
        .unwrap()
        .mode = "round-robin".into();
    let done = session
        .plan_and_deploy(&plan, limits.clone(), 1, &call, &mut routes, |_| {
            panic!("the approved run already committed its effect");
        })
        .unwrap();
    let State::Succeeded { report, .. } = done.decision.state else {
        panic!("expected a settled configuration report");
    };
    assert_eq!(
        session
            .inspect(done.cursor.run)
            .unwrap()
            .settlement
            .unwrap()
            .report,
        report
    );
    let exhausted = Limits {
        transitions_left: 0,
        ..limits
    };
    assert_eq!(
        session.advance(done.cursor, &exhausted).unwrap().state,
        done.decision.state
    );
    assert_eq!(fixture.state().pools["/P/shop"].mode, "round-robin");
    assert!(fixture.state().data_groups.contains_key(fence));
    assert_eq!(fixture.state().commits, 1);
}
