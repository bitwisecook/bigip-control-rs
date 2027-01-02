// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::engine::{
    As3, Completion, Effects, EngineError, TenantOutcome, TenantProof,
};
use bigip_planner::as3::{Effect, ObjectChange, Review};

use super::{
    AuthorityStamp, BTreeMap, BTreeSet, Class, Declaration, FixturePack, Footprint, Graph,
    ObjectId, Pack, Time, Unsupported, digest, fixture, native, placement, unit,
};

fn evidence(tenant: &str) -> Review {
    Review {
        version: "3.56.0-10".into(),
        lock_key: Some("observed-lock-v7".into()),
        changes: vec![ObjectChange {
            effect: Effect::Create,
            kind: "ltm virtual".into(),
            path: format!("/{tenant}/App/web"),
            properties: BTreeSet::new(),
        }],
        drift: Vec::new(),
    }
}

fn engine(authority: &AuthorityStamp, tenants: &[&str]) -> As3 {
    let names = tenants.iter().map(|name| (*name).into()).collect();
    let reviews = tenants
        .iter()
        .map(|name| ((*name).into(), evidence(name)))
        .collect();
    let effects = Effects {
        complete: true,
        qualification: digest("as3-reviewed-on-build"),
        saves: true,
        changed_membership: false,
        generated: [ObjectId::new(
            &authority.authority,
            "ltm/pool",
            "/Tenant/App/generated-pool",
        )]
        .into(),
    };
    As3::freeze(authority.clone(), &names, reviews, effects).unwrap()
}

struct Engines {
    native_kind: &'static str,
    native_path: &'static str,
}

impl Pack for Engines {
    fn pin(&self) -> &'static str {
        "estate-engine-fixture@1"
    }

    fn footprint(
        &self,
        unit: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        let authority = authority.unwrap();
        if unit.name == "as3" {
            return Ok(engine(authority, &["Tenant"]).footprint().clone());
        }
        let mut footprint = FixturePack.footprint(unit, Some(authority))?;
        footprint.changes = [ObjectId::new(
            &authority.authority,
            self.native_kind,
            self.native_path,
        )]
        .into();
        Ok(footprint)
    }
}

#[test]
fn a_whole_as3_tenant_conflicts_with_native_objects_and_generated_children() {
    let mut program = fixture();
    program.relationships.clear();
    program.joins.clear();
    program.declarations = vec![
        unit("as3", Class::Service, native("web")),
        unit("native", Class::Service, native("web")),
    ];
    let placement = placement("public", "web");
    for (native_kind, native_path) in [
        ("ltm/pool", "/Tenant/App/generated-pool"),
        ("ltm/pool", "/Tenant/Another/native-pool"),
        ("sys/config", "/Tenant"),
    ] {
        assert!(
            Graph::compile(
                &program,
                &placement,
                Some(&Engines {
                    native_kind,
                    native_path
                })
            )
            .is_err(),
            "expected a tenant conflict for {native_kind} {native_path}",
        );
    }
    let graph = Graph::compile(
        &program,
        &placement,
        Some(&Engines {
            native_kind: "ltm/pool",
            native_path: "/Other/Tenant/native-pool",
        }),
    )
    .unwrap();
    let footprint = &graph.units()["as3"].footprint;
    assert_eq!(footprint.tenants, ["Tenant".into()].into());
    assert!(
        footprint
            .required_facets
            .iter()
            .any(|(_, name)| name == "as3-save")
    );
    assert!(footprint.changes.contains(&ObjectId::new(
        "east-web",
        "ltm/pool",
        "/Tenant/App/generated-pool"
    )));
}

#[test]
fn stale_locks_hidden_membership_and_partially_realised_tenants_cannot_succeed() {
    let placement = placement("public", "web");
    let authority = &placement.proposal().selected["web"];
    let as3 = engine(authority, &["Tenant", "Second"]);
    let mut reviews = BTreeMap::from([
        ("Tenant".into(), evidence("Tenant")),
        ("Second".into(), evidence("Second")),
    ]);
    as3.precondition(authority, &reviews).unwrap();
    reviews.get_mut("Second").unwrap().lock_key = Some("other-writer".into());
    assert!(matches!(
        as3.precondition(authority, &reviews),
        Err(EngineError::Stale)
    ));
    let hidden = Effects {
        complete: true,
        qualification: digest("review"),
        saves: true,
        changed_membership: true,
        generated: BTreeSet::new(),
    };
    assert!(matches!(
        As3::freeze(
            authority.clone(),
            &["Tenant".into(), "Second".into()].into(),
            reviews,
            hidden
        ),
        Err(EngineError::Scope)
    ));
    let attempt = digest("as3-attempt");
    let both: BTreeSet<_> = authority
        .physical
        .iter()
        .map(|member| format!("{}#{}", member.physical_id, member.incarnation))
        .collect();
    let mut proofs = BTreeMap::from([
        (
            "Tenant".into(),
            TenantProof {
                outcome: TenantOutcome::Succeeded,
                effective: true,
                saved_members: both.clone(),
                evidence: digest("both-peers"),
            },
        ),
        (
            "Second".into(),
            TenantProof {
                outcome: TenantOutcome::Failed,
                effective: false,
                saved_members: BTreeSet::new(),
                evidence: digest("as3-refused"),
            },
        ),
    ]);
    assert_eq!(
        as3.verify(attempt, attempt, Time(20), Time(12), &proofs)
            .unwrap(),
        Completion::Partial {
            succeeded: ["Tenant".into()].into(),
            failed: ["Second".into()].into(),
            pending: BTreeSet::new()
        }
    );
    let second = proofs.get_mut("Second").unwrap();
    second.outcome = TenantOutcome::Succeeded;
    second.effective = true;
    second.saved_members = both.iter().take(1).cloned().collect();
    assert!(
        matches!(as3.verify(attempt, attempt, Time(20), Time(12), &proofs), Ok(Completion::Partial { pending, .. }) if pending == BTreeSet::from(["Second".into()]))
    );
    proofs.get_mut("Second").unwrap().saved_members = both;
    assert_eq!(
        as3.verify(attempt, attempt, Time(20), Time(12), &proofs)
            .unwrap(),
        Completion::Succeeded
    );
}
