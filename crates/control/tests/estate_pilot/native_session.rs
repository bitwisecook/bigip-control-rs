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
        decision::{Action, Limits, State},
        history::{Accept, ConditionalStore, History, StorageError},
        session::{Access, Approval, Authorizer, DirectPlan, Session},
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

struct PairEvidence;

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
    let stage = NativeStage::compile(&NativeStageInput { name: "origin-pool", slot: "pair", definition: digest("shop@1"),
        document: "version: 1\napplication: commerce/shop\nowner: commerce\ncomponents:\n  pool: {kind: ltm/pool, role: edge, name: /P/shop, spec: {load-balancing-mode: round-robin}}\n",
        supplies: &BTreeMap::new(), placement: &placement, qualified: &selected, authorities: &authorities }).unwrap();
    let fixture = Fixture::with_pool("/P/shared", &[]);
    let adaptor = Adaptor::open(
        [(
            "east-edge",
            RestDriver::new(Connection::exchange(fixture.clone())),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let review =
        ReviewedNativeStage::preview(stage, &adaptor.device("east-edge").unwrap(), &call).unwrap();
    let compiled = preview(&review, &selected);
    let mut executor = NativeExecutor::open(adaptor, PairEvidence);
    executor
        .register(compiled.graph(), "origin-pool", review)
        .unwrap();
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
        .plan_and_deploy(&plan, limits.clone(), 2, &call, &mut executor, |_| {
            Approval::Deferred
        })
        .unwrap();
    assert_eq!(first.decision.state, State::NeedsApproval);
    assert!(!fixture.state().pools.contains_key("/P/shop"));
    assert_eq!(fixture.state().commits, 0);
    let done = session
        .plan_and_deploy(&plan, limits, 2, &call, &mut executor, |candidate| {
            assert_eq!(Some(candidate), first.decision.candidate);
            Approval::Granted {
                evidence: digest("pool-approval"),
                valid_until: 110,
            }
        })
        .unwrap();
    assert_eq!(done.decision.action, Some(Action::Settle));
    assert_eq!(fixture.state().pools["/P/shop"].mode, "round-robin");
    assert_eq!(fixture.state().commits, 1);
}
