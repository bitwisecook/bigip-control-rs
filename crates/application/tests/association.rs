// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_application::association::{
    Association, Coverage, Index, Lookup, Match, Observation, Resolver, WorkloadId, lookup,
};
use bigip_call::{Call, Class, Problem};
use bigip_object::ObjectId;

fn source(entries: Vec<Association>) -> Observation {
    Observation {
        source: "fixture-registry".into(),
        revision: Some("rv-4".into()),
        coverage: Coverage::Partial {
            reason: "one partition was unread".into(),
        },
        associations: entries,
    }
}

#[test]
fn an_exact_child_key_is_indexed_both_ways_with_its_source() -> Result<(), Problem> {
    let first = WorkloadId::new("registry", "checkout");
    let second = WorkloadId::new("naming", "checkout");
    let parent = ObjectId::new("east", "ltm/pool", "/Shop/backend");
    let member = ObjectId {
        authority: parent.authority.clone(),
        object: parent
            .object
            .clone()
            .part("ltm/pool/members", "/Shop/web:443"),
    };
    let other_parent = ObjectId::new("east", "ltm/pool", "/Shop/other");
    let other_member = ObjectId {
        authority: other_parent.authority,
        object: other_parent
            .object
            .part("ltm/pool/members", "/Shop/web:443"),
    };
    let one = Association {
        workload: first.clone(),
        object: member.clone(),
        interpretation: Match::Matched,
    };
    let two = Association {
        workload: second,
        object: member.clone(),
        interpretation: Match::Matched,
    };
    let call = Call::new();
    let index = Index::new(&call, vec![source(vec![one.clone(), two.clone()])])?;
    let reverse = lookup(&call, &index, Lookup::Object(member))?;
    assert_eq!(reverse.observations(), &[source(vec![one.clone(), two])]);
    let forward = lookup(&call, &index, Lookup::Workload(first))?;
    assert_eq!(forward.observations(), &[source(vec![one])]);
    let absent = lookup(&call, &index, Lookup::Object(other_member))?;
    assert_eq!(absent.observations(), &[source(vec![])]);
    let unavailable = Observation {
        revision: None,
        ..source(vec![])
    };
    let index = Index::new(&call, vec![unavailable.clone()])?;
    let unknown = lookup(&call, &index, absent.lookup().clone())?;
    assert_eq!(unknown.observations(), &[unavailable]);
    Ok(())
}

#[test]
fn invalid_source_snapshots_are_refused() {
    let call = Call::new();
    let entry = Association {
        workload: WorkloadId::new("registry", "checkout"),
        object: ObjectId::new("east", "ltm/pool", "/Shop/backend"),
        interpretation: Match::Ambiguous {
            reason: "two candidates".into(),
        },
    };
    let observed = source(vec![entry.clone()]);
    assert!(Index::new(&call, vec![observed.clone(), observed.clone()]).is_err());
    assert!(Index::new(&call, vec![source(vec![entry.clone(), entry])]).is_err());
    let mut invalid = observed;
    invalid.revision = None;
    assert!(Index::new(&call, vec![invalid]).is_err());
}

struct Late;

impl Resolver for Late {
    fn observe(&self, call: &Call, _: &Lookup) -> Result<Vec<Observation>, Problem> {
        call.cancel();
        Ok(vec![source(vec![])])
    }
}

#[test]
fn a_cancelled_lookup_rejects_late_evidence() {
    let call = Call::new();
    let criteria = Lookup::Workload(WorkloadId::new("registry", "checkout"));
    let error = lookup(&call, &Late, criteria).unwrap_err();
    assert_eq!(error.class, Class::Cancelled);
}
