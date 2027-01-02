// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use bigip_object::Provenance;
use bigip_planner::{Change, Edit, FieldPath, Operation};

fn present(kind: &str, name: &str, fields: &[(&str, Value)]) -> (ObjectRef, Observation) {
    let key = ObjectRef::new(kind, name);
    let mut observation = Observation::present(
        "lab",
        key.clone(),
        Provenance {
            source: "rest".into(),
            revision: Some(10),
            complete: true,
        },
    );
    for (field, value) in fields {
        observation
            .fields
            .insert((*field).into(), FieldState::explicit(value.clone()));
    }
    (key, observation)
}

fn text(t: &str) -> Value {
    Value::Text(t.into())
}

fn set(key: &ObjectRef, field: &str, value: Value) -> Edit {
    Edit::Set {
        key: key.clone(),
        path: FieldPath::new([field]),
        value,
    }
}

fn rest_units(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Vec<Unit> {
    let preview = crate::appliance::preview(baselines, edits, None);
    assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
    preview.units_for_execution().to_vec()
}

fn tmsh_units(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
) -> Result<Vec<Unit>, Problem> {
    let plan = bigip_planner::plan(baselines, edits);
    let change = crate::port::ChangeSet {
        baselines: baselines.values().cloned().collect(),
        operations: plan.operations,
    };
    arrange(baselines, crate::codec::tmsh::units(&change)?, true)
}

fn natives(units: &[Unit]) -> Vec<Vec<String>> {
    units
        .iter()
        .map(|unit| unit.steps.iter().map(Step::native).collect())
        .collect()
}

#[test]
fn the_catalogue_gives_each_cycle() {
    let access = owned_by(&Kind::new("apm/profile/access")).unwrap();
    assert_eq!(access.apply, Apply::Increment);
    assert!(!access.idempotent);
    assert_eq!(access.settle, 2);
    assert!(access.covers(&Kind::new("apm/policy/agent/ending-allow")));
    assert!(access.covers(&Kind::new("apm/policy/policy-item")));
    assert!(!access.covers(&Kind::new("ltm/pool")));
    assert!(access.inside(&Kind::new("apm/profile/access"), Some("inactivity-timeout")));

    let policy = owned_by(&Kind::new("ltm/policy")).unwrap();
    assert_eq!(policy.apply, Apply::Publish);
    assert_eq!(policy.stored, Stored::Draft("Drafts".into()));
    let owner = ObjectRef::new("ltm/policy", "/P/lp");
    assert_eq!(
        policy.draft_of(&owner),
        Some(ObjectRef::new("ltm/policy", "/P/Drafts/lp"))
    );
    assert_eq!(
        policy.draft_of(&ObjectRef::new("ltm/policy", "/P/f/lp")),
        None
    );
    assert_eq!(
        owned_by(&Kind::new("asm/policy")).unwrap().applier,
        Applier::Both
    );
}

#[test]
fn a_published_policy_gets_a_draft_then_a_fenced_publish() {
    let (key, policy) = present("ltm/policy", "/P/lp", &[("description", text("old"))]);
    let baselines = BTreeMap::from([(key.clone(), policy)]);
    let units = rest_units(&baselines, &[set(&key, "description", text("blue"))]);
    assert_eq!(
        natives(&units),
        [
            vec!["PATCH /mgmt/tm/ltm/policy/~P~lp?options=create-draft {}".to_owned()],
            vec![
                r#"PATCH /mgmt/tm/ltm/policy/~P~Drafts~lp {"description":"blue"}"#.to_owned(),
                r#"POST /mgmt/tm/ltm/policy {"command":"publish","name":"/P/Drafts/lp"}"#
                    .to_owned(),
            ],
        ]
    );
    // Each unit has a fence of its own, and the conflict key is the
    // published policy, which the readback reads.
    assert!(
        units
            .iter()
            .all(|u| u.key == key && u.guarantee == Guarantee::AtomicFenced)
    );
    assert_ne!(units[0].fence, units[1].fence);
    assert!(units[1].needs.iter().any(|n| n.operation == "publish"));
    assert!(units[0].needs.iter().any(|n| n.operation == "create-draft"));
}

#[test]
fn a_policy_with_a_draft_of_another_writer_is_refused() {
    let (key, mut policy) = present("ltm/policy", "/P/lp", &[("description", text("old"))]);
    policy.activation = rest_activation(&key, &json!({"draftCopy": "/P/Drafts/lp"}), || None);
    assert_eq!(
        policy.activation.as_ref().unwrap().unapplied,
        Unapplied::Yes
    );
    let baselines = BTreeMap::from([(key.clone(), policy)]);
    let preview =
        crate::appliance::preview(&baselines, &[set(&key, "description", text("blue"))], None);
    assert_eq!(preview.blockers[0].code, "bigip.cycle.pending");
    assert_eq!(preview.units_for_execution(), []);
}

#[test]
fn a_new_policy_is_made_as_a_draft_and_published_in_one_unit() {
    let key = ObjectRef::new("ltm/policy", "/P/lq");
    let mut absent = present("ltm/policy", "/P/lq", &[]).1;
    absent.presence = Presence::Absent;
    let baselines = BTreeMap::from([(key.clone(), absent)]);
    let edit = Edit::Add {
        key: key.clone(),
        fields: BTreeMap::from([("strategy".into(), text("first-match"))]),
    };
    let units = rest_units(&baselines, &[edit]);
    assert_eq!(units.len(), 1);
    let Step::Rest { body, path, .. } = &units[0].steps[0] else {
        panic!("a REST step")
    };
    assert_eq!(path, "/mgmt/tm/ltm/policy");
    assert_eq!(body["subPath"], "Drafts");
    assert_eq!(body["name"], "lq");
    assert_eq!(
        units[0].steps[1].native(),
        r#"POST /mgmt/tm/ltm/policy {"command":"publish","name":"/P/Drafts/lq"}"#
    );
}

#[test]
fn a_review_can_store_a_new_policy_draft_without_publishing() {
    let (key, mut owner) = present("ltm/policy", "/P/new-policy", &[]);
    let (draft, mut stored) = present("ltm/policy", "/P/Drafts/new-policy", &[]);
    owner.presence = Presence::Absent;
    stored.presence = Presence::Absent;
    let mut baselines = BTreeMap::from([(key.clone(), owner), (draft.clone(), stored)]);
    let edits = [
        Edit::Add {
            key: key.clone(),
            fields: BTreeMap::from([("strategy".into(), text("first-match"))]),
        },
        Edit::Activation {
            key,
            mode: Mode::Draft,
        },
    ];
    let units = rest_units(&baselines, &edits);
    assert_eq!(units.len(), 1);
    let unit = &units[0];
    assert_eq!(unit.guarantee, Guarantee::AtomicFenced);
    assert_eq!(unit.steps.len(), 1);
    assert!(matches!(&unit.steps[0], Step::Rest { body, .. }
        if body["subPath"] == "Drafts" && body["name"] == "new-policy"));
    assert!(!unit.needs.iter().any(|need| need.operation == "publish"));

    baselines.get_mut(&draft).unwrap().presence = Presence::Present;
    let preview = crate::appliance::preview(&baselines, &edits, None);
    assert_eq!(preview.blockers[0].code, "bigip.cycle.pending");
    assert_eq!(preview.units_for_execution(), []);
}

#[test]
fn publication_plans_only_the_exact_observed_routing_draft() {
    let (key, mut owner) = present("ltm/policy", "/P/new-policy", &[]);
    owner.presence = Presence::Absent;
    let (draft, mut stored) = present(
        "ltm/policy",
        "/P/Drafts/new-policy",
        &[
            ("status", text("draft")),
            ("strategy", text("/Common/first-match")),
        ],
    );
    let rule = key.clone().part("ltm/policy/rules", "protect");
    let action = text("asm enable policy /Common/shop-waf");
    let mut existing = Observation::present(
        "lab",
        draft.clone().part("ltm/policy/rules", "protect"),
        stored.provenance.clone(),
    );
    existing
        .fields
        .insert("actions".into(), FieldState::explicit(action.clone()));
    existing
        .fields
        .insert("conditions".into(), FieldState::Unset);
    stored.parts.insert("protect".into(), existing);
    let mut baselines = BTreeMap::from([(key.clone(), owner), (draft.clone(), stored)]);
    let edits = [
        Edit::Add {
            key: key.clone(),
            fields: BTreeMap::from([("strategy".into(), text("/Common/first-match"))]),
        },
        Edit::Add {
            key: rule,
            fields: BTreeMap::from([
                ("ordinal".into(), Value::Integer(0)),
                ("actions".into(), action),
            ]),
        },
        Edit::Activation {
            key,
            mode: Mode::PublishDraft,
        },
    ];
    let units = rest_units(&baselines, &edits);
    assert_eq!(
        natives(&units),
        [[r#"POST /mgmt/tm/ltm/policy {"command":"publish","name":"/P/Drafts/new-policy"}"#]]
    );
    assert_eq!(units[0].guarantee, Guarantee::AtomicFenced);
    baselines
        .get_mut(&draft)
        .unwrap()
        .parts
        .get_mut("protect")
        .unwrap()
        .fields
        .insert(
            "actions".into(),
            FieldState::explicit(text("asm enable policy /Common/other-waf")),
        );
    let rejected = crate::appliance::preview(&baselines, &edits, None);
    assert_eq!(rejected.blockers[0].code, "bigip.cycle.pending");
    assert_eq!(rejected.units_for_execution(), []);
}

/// A profile, its access policy and two items, as a REST load gives them.
fn access() -> BTreeMap<ObjectRef, Observation> {
    access_with(Unapplied::No)
}

fn access_with(unapplied: Unapplied) -> BTreeMap<ObjectRef, Observation> {
    let mut baselines = access_objects();
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    baselines.get_mut(&profile).unwrap().activation = Some(Activation {
        owner: profile.clone(),
        stored: Some(10),
        active: Some(3),
        unapplied,
        applier: Applier::Plan,
        source: "rest".into(),
    });
    baselines
}

fn access_objects() -> BTreeMap<ObjectRef, Observation> {
    BTreeMap::from([
        present(
            "apm/profile/access",
            "/P/ap",
            &[
                ("access-policy", text("/P/ap")),
                ("tm-generation", Value::Integer(3)),
                ("inactivity-timeout", Value::Integer(900)),
            ],
        ),
        present(
            "apm/policy/access-policy",
            "/P/ap",
            &[
                ("items", Value::List(vec![text("/P/ent"), text("/P/end")])),
                ("start-item", text("/P/ent")),
                ("default-ending", text("/P/end")),
            ],
        ),
        present(
            "apm/policy/policy-item",
            "/P/ent",
            &[("caption", text("Start"))],
        ),
        present(
            "apm/policy/policy-item",
            "/P/end",
            &[("caption", text("Deny"))],
        ),
    ])
}

#[test]
fn an_item_change_finds_its_profile_and_adds_one_apply() {
    let baselines = access();
    let ent = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    let end = ObjectRef::new("apm/policy/policy-item", "/P/end");
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    assert_eq!(
        owners_of(&baselines, owned_by(&profile.kind).unwrap(), &ent),
        std::slice::from_ref(&profile)
    );
    let units = rest_units(
        &baselines,
        &[
            set(&ent, "caption", text("Begin")),
            set(&end, "caption", text("No")),
        ],
    );
    // Two stores, then one apply of the profile from its active generation.
    assert_eq!(units.len(), 3);
    assert_eq!(units[2].key, profile);
    assert_eq!(units[2].route, crate::codec::rest::ACCESS_APPLY_ROUTE);
    assert_eq!(units[2].baseline, Some(3));
    assert_eq!(
        units[2].steps[0].native(),
        r#"PATCH /mgmt/tm/apm/profile/access/~P~ap {"generationAction":"increment"}"#
    );
}

#[test]
fn a_profile_setting_is_inside_the_cycle_without_evidence() {
    let baselines = access();
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    let units = rest_units(
        &baselines,
        &[set(&profile, "inactivity-timeout", Value::Integer(600))],
    );
    assert_eq!(units.len(), 2);
    assert_eq!(units[1].route, crate::codec::rest::ACCESS_APPLY_ROUTE);
}

#[test]
fn a_member_with_no_owner_in_the_view_is_refused() {
    let (key, item) = present(
        "apm/policy/policy-item",
        "/P/lone",
        &[("caption", text("x"))],
    );
    let baselines = BTreeMap::from([(key.clone(), item)]);
    let preview = crate::appliance::preview(&baselines, &[set(&key, "caption", text("y"))], None);
    assert_eq!(preview.blockers[0].code, "bigip.cycle.owner");
}

#[test]
fn a_link_to_the_owner_moves_after_its_apply() {
    let mut baselines = access();
    let (virtual_key, server) = present("ltm/virtual", "/P/vs", &[("description", text("a"))]);
    baselines.insert(virtual_key.clone(), server);
    let ent = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    // The draft names the virtual server first: it attaches the profile.
    let units = rest_units(
        &baselines,
        &[
            set(&virtual_key, "description", text("uses /P/ap")),
            set(&ent, "caption", text("Begin")),
        ],
    );
    let keys: Vec<String> = units.iter().map(|u| u.key.to_string()).collect();
    assert_eq!(keys.len(), 3);
    assert!(keys[0].contains("/P/ent"));
    assert!(
        keys[1].contains("apm profile access") || units[1].key.kind.path() == "apm/profile/access"
    );
    assert_eq!(units[2].key, virtual_key);
}

#[test]
fn tmsh_gives_the_same_cycle_steps() {
    let (key, policy) = present("ltm/policy", "/P/lp", &[("description", text("old"))]);
    let baselines = BTreeMap::from([(key.clone(), policy)]);
    let units = tmsh_units(&baselines, &[set(&key, "description", text("blue"))]).unwrap();
    let natives = natives(&units);
    assert_eq!(natives[0], ["modify ltm policy /P/lp create-draft"]);
    assert!(
        natives[1][0].starts_with("modify ltm policy /P/Drafts/lp "),
        "{natives:?}"
    );
    assert_eq!(natives[1][1], "publish ltm policy /P/Drafts/lp");

    // A name with a space is one word, also in the draft.
    let (key, policy) = present("ltm/policy", "/P/l p", &[("description", text("old"))]);
    let baselines = BTreeMap::from([(key.clone(), policy)]);
    let units = tmsh_units(&baselines, &[set(&key, "description", text("blue"))]).unwrap();
    let natives = self::natives(&units);
    assert_eq!(natives[0], ["modify ltm policy \"/P/l p\" create-draft"]);
    let edit = "modify ltm policy \"/P/Drafts/l p\" ";
    assert!(natives[1][0].starts_with(edit), "{natives:?}");
    assert_eq!(natives[1][1], "publish ltm policy \"/P/Drafts/l p\"");

    let baselines = access();
    let ent = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    let units = tmsh_units(&baselines, &[set(&ent, "caption", text("Begin"))]).unwrap();
    assert_eq!(
        units[1].steps[0].native(),
        "modify apm profile access /P/ap generation-action increment"
    );
    assert_eq!(units[1].baseline, Some(3));
}

/// A codec that sends nothing: a preview is pure.
struct NoCarrier;

impl bigip_transport::TmshCarrier for NoCarrier {
    fn run(
        &self,
        _: &bigip_call::Call,
        _: &bigip_transport::TmshRequest,
    ) -> Result<bigip_transport::TmshReply, Problem> {
        unreachable!("a preview sends nothing")
    }
}

#[test]
fn tmsh_shows_an_attached_access_profile_in_place_and_refuses_its_copy() {
    let mut baselines = access();
    let (key, mut server) = present("ltm/virtual", "/P/vs", &[]);
    let profiles = "{\n    P/ap {\n        context all\n    }\n}";
    server
        .fields
        .insert("profiles".into(), FieldState::Opaque(profiles.into()));
    baselines.insert(key, server);
    let ent = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    let codec = crate::codec::tmsh::TmshCodec::new(NoCarrier);
    let mut edits = vec![set(&ent, "caption", text("Begin"))];
    let preview = crate::appliance::preview(&baselines, &edits, Some(&codec));
    assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
    assert_eq!(preview.in_place.len(), 1);
    edits.push(Edit::Activation {
        key: profile,
        mode: Mode::Copy,
    });
    let preview = crate::appliance::preview(&baselines, &edits, Some(&codec));
    assert_eq!(preview.blockers.len(), 1);
    assert_eq!(preview.blockers[0].code, "bigip.copy.driver");
}

#[test]
fn the_markers_give_the_activation() {
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    let stats = json!({"entries": {"https://localhost/x": {"nestedStats": {"entries": {
        "configSyncState": {"description": "Required"}}}}}});
    let activation = rest_activation(
        &profile,
        &json!({"generation": 1588, "tmGeneration": 2}),
        || Some(stats),
    )
    .unwrap();
    assert_eq!(activation.unapplied, Unapplied::Yes);
    assert_eq!(activation.active, Some(2));
    assert_eq!(activation.stored, Some(1588));
    // No statistics: the marker is unknown, not "no".
    let unread = rest_activation(&profile, &json!({"tmGeneration": 2}), || None).unwrap();
    assert_eq!(unread.unapplied, Unapplied::Unknown);
    let show = "----\n    Apply Access Policy: Not-Required   \n----";
    let by_tmsh = tmsh_activation(&profile, &BTreeMap::new(), Some(show)).unwrap();
    assert_eq!(by_tmsh.unapplied, Unapplied::No);
    // A kind that owns no cycle has no activation.
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    assert!(rest_activation(&pool, &json!({}), || None).is_none());
    let policy = ObjectRef::new("ltm/policy", "/P/lp");
    assert_eq!(
        rest_activation(&policy, &json!({"generation": 5}), || None)
            .unwrap()
            .unapplied,
        Unapplied::No
    );
}

#[test]
fn an_owner_with_pending_changes_or_no_marker_is_refused() {
    let ent = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    let edit = [set(&ent, "caption", text("Begin"))];
    let refused = |baselines: &BTreeMap<ObjectRef, Observation>| {
        let preview = crate::appliance::preview(baselines, &edit, None);
        assert_eq!(preview.units_for_execution(), []);
        preview.blockers[0].code.clone()
    };
    assert_eq!(refused(&access_with(Unapplied::Yes)), "bigip.cycle.pending");
    assert_eq!(
        refused(&access_with(Unapplied::Unknown)),
        "bigip.cycle.unknown"
    );
    assert_eq!(refused(&access_objects()), "bigip.cycle.unknown");
}

#[test]
fn a_read_of_a_member_reads_the_kinds_that_reach_its_owner() {
    let reach = |kind: &str| -> Vec<String> {
        super::reach(&Kind::new(kind))
            .iter()
            .map(Kind::path)
            .collect()
    };
    assert_eq!(
        reach("apm/policy/policy-item"),
        [
            "apm/profile/access",
            "apm/policy/access-policy",
            "apm/policy/policy-item"
        ]
    );
    assert_eq!(reach("apm/profile/access"), Vec::<String>::new());
    assert_eq!(reach("ltm/policy"), Vec::<String>::new());
    assert_eq!(reach("ltm/pool"), Vec::<String>::new());
}

#[test]
fn a_copy_that_a_stopped_run_left_is_used_again() {
    let mut baselines = access();
    let (key, mut server) = present("ltm/virtual", "/P/vs", &[]);
    let profiles = FieldState::Opaque("/P/ap".into());
    server.fields.insert("profiles".into(), profiles);
    baselines.insert(key, server);
    let edits = [
        set(
            &ObjectRef::new("apm/policy/policy-item", "/P/ent"),
            "caption",
            text("Begin"),
        ),
        Edit::Activation {
            key: ObjectRef::new("apm/profile/access", "/P/ap"),
            mode: Mode::Copy,
        },
    ];
    let units = rest_units(&baselines, &edits);
    let copy = units[0].key.clone();
    assert!(copy.name.as_deref().unwrap().starts_with("/P/ap_g"));
    // The stopped run stored its change in the copy and did not apply it.
    let mut left = access_with(Unapplied::Yes)
        .remove(&ObjectRef::new("apm/profile/access", "/P/ap"))
        .unwrap();
    left.key = copy.clone();
    let policy = FieldState::explicit(text(copy.name.as_deref().unwrap()));
    left.fields.insert("access-policy".into(), policy);
    baselines.insert(copy, left);
    assert_eq!(rest_units(&baselines, &edits).len(), units.len());
}

/// The access policy with a logon page and its customization group.
fn access_with_a_logon_page() -> BTreeMap<ObjectRef, Observation> {
    let mut baselines = access();
    let entry = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    baselines.get_mut(&entry).unwrap().fields.insert(
        "agents".into(),
        FieldState::explicit(Value::List(vec![text("/P/logon")])),
    );
    let group = ("customization-group", text("/P/logon_ui"));
    let page = ("post-var-name1", text("username"));
    baselines.extend([
        present("apm/policy/agent/logon-page", "/P/logon", &[page, group]),
        present(
            "apm/policy/customization-group",
            "/P/logon_ui",
            &[("type", text("logon"))],
        ),
    ]);
    baselines
}

/// The links of a policy item are in its nested blocks. A baseline of
/// `bigip-control-v4` has a list of names.
#[test]
fn an_agent_in_a_block_reaches_its_profile() {
    let mut baselines = access_with_a_logon_page();
    let entry = ObjectRef::new("apm/policy/policy-item", "/P/ent");
    let agent = ObjectRef::new("apm/policy/agent/logon-page", "/P/logon");
    let profile = ObjectRef::new("apm/profile/access", "/P/ap");
    let cycle = super::cycle_of(&agent.kind).unwrap();
    assert_eq!(
        super::owners_of(&baselines, cycle, &agent),
        std::slice::from_ref(&profile)
    );
    let item = baselines.get_mut(&entry).unwrap();
    item.fields.remove("agents");
    let key = ObjectRef {
        parent: Some(Box::new(entry.clone())),
        ..ObjectRef::new("apm/policy/policy-item/agents", "/P/logon")
    };
    let mut block = item.clone();
    block.key = key;
    block.fields = [("name".into(), FieldState::explicit(text("/P/logon")))].into();
    item.blocks.insert("agents".into(), vec![block]);
    assert_eq!(super::owners_of(&baselines, cycle, &agent), [profile]);
}

#[test]
fn a_change_of_an_agent_adds_one_apply_of_its_profile() {
    let baselines = access_with_a_logon_page();
    let agent = ObjectRef::new("apm/policy/agent/logon-page", "/P/logon");
    let edits = [set(&agent, "post-var-name1", text("user"))];
    assert_eq!(
        natives(&rest_units(&baselines, &edits)),
        [
            [r#"PATCH /mgmt/tm/apm/policy/agent/logon-page/~P~logon {"postVarName1":"user"}"#],
            [r#"PATCH /mgmt/tm/apm/profile/access/~P~ap {"generationAction":"increment"}"#],
        ]
    );
    assert_eq!(
        natives(&tmsh_units(&baselines, &edits).unwrap()),
        [
            ["modify apm policy agent logon-page /P/logon { post-var-name1 user }"],
            ["modify apm profile access /P/ap generation-action increment"],
        ]
    );
}

#[test]
fn a_change_of_a_customization_group_applies_the_profile_that_its_agent_reaches() {
    let mut baselines = access_with_a_logon_page();
    let group = ObjectRef::new("apm/policy/customization-group", "/P/logon_ui");
    let edits = [set(&group, "type", text("logout"))];
    assert_eq!(
        natives(&rest_units(&baselines, &edits)),
        [
            [r#"PATCH /mgmt/tm/apm/policy/customization-group/~P~logon_ui {"type":"logout"}"#],
            [r#"PATCH /mgmt/tm/apm/profile/access/~P~ap {"generationAction":"increment"}"#],
        ]
    );

    // Without the agent, no link goes to the profile.
    baselines.remove(&ObjectRef::new("apm/policy/agent/logon-page", "/P/logon"));
    let preview = crate::appliance::preview(&baselines, &edits, None);
    assert_eq!(preview.blockers[0].code, "bigip.cycle.owner");
}

/// A member of the firewall in this state of its compiler.
fn member(
    kind: &str,
    fields: &[(&str, Value)],
    unapplied: Unapplied,
    applier: Applier,
) -> (ObjectRef, Observation) {
    let (key, mut member) = present(kind, "/P/x", fields);
    member.activation = Some(Activation {
        owner: ObjectRef::new("security/firewall/current-state", ""),
        stored: None,
        active: None,
        unapplied,
        applier,
        source: "rest".into(),
    });
    (key, member)
}

const LISTS: [&str; 5] = [
    "security/firewall/address-list",
    "security/firewall/port-list",
    "security/firewall/rule-list",
    "net/address-list",
    "net/port-list",
];

#[test]
fn a_description_of_a_list_of_the_firewall_adds_no_apply() {
    for kind in LISTS {
        // Something of another writer waits, and this change does not touch it.
        for unapplied in [Unapplied::No, Unapplied::Yes] {
            let old = [("description", text("old"))];
            let (key, member) = member(kind, &old, unapplied, Applier::Plan);
            let baselines = BTreeMap::from([(key.clone(), member)]);
            let edits = [set(&key, "description", text("blue"))];
            assert_eq!(
                natives(&rest_units(&baselines, &edits)),
                [[format!(
                    r#"PATCH /mgmt/tm/{kind}/~P~x {{"description":"blue"}}"#
                )]]
            );
            let words = kind.replace('/', " ");
            assert_eq!(
                natives(&tmsh_units(&baselines, &edits).unwrap()),
                [[format!("modify {words} /P/x {{ description blue }}")]]
            );
        }
    }
}

/// The units of a store of these operations, with what the cycle adds.
fn stored(key: &ObjectRef, member: Observation, operations: &[Operation]) -> usize {
    let mut unit = crate::codec::firewall::apply_unit(&key.kind, true, false);
    unit.key = key.clone();
    unit.route = "route:rest-object:1".into();
    unit.operations = operations.to_vec();
    let baselines = BTreeMap::from([(key.clone(), member)]);
    arrange(&baselines, vec![unit], false).unwrap().len() - 1
}

#[test]
fn the_content_of_a_list_of_the_firewall_adds_one_apply() {
    for kind in LISTS {
        let (key, member) = member(kind, &[], Unapplied::No, Applier::Plan);
        // An entry is content, and so is each field of the entry.
        let entry = key.clone().part(&*format!("{kind}/entries"), "e");
        let operation = |target: &ObjectRef, field: Option<&str>, change: Change| Operation {
            target: target.clone(),
            field: field.map(Into::into),
            change,
            inverse: Change::Clear,
        };
        for operations in [
            [operation(&key, Some("entries"), Change::Set(text("e")))],
            [operation(&entry, None, Change::Create(BTreeMap::new()))],
            [operation(&entry, None, Change::Delete)],
            [operation(&entry, Some("description"), Change::Clear)],
        ] {
            assert_eq!(
                stored(&key, member.clone(), &operations),
                1,
                "{operations:?}"
            );
        }
        // No rule uses a new list, or one that the device lets go.
        let applies = usize::from(!kind.ends_with("address-list"));
        for change in [Change::Create(BTreeMap::new()), Change::Delete] {
            let whole = [operation(&key, None, change)];
            assert_eq!(stored(&key, member.clone(), &whole), applies, "{kind}");
        }
    }
}

#[test]
fn a_new_member_of_the_firewall_waits_for_the_change_of_another_writer() {
    for (unapplied, code) in [
        (Unapplied::Yes, "bigip.cycle.pending"),
        (Unapplied::Unknown, "bigip.cycle.unknown"),
    ] {
        let (key, mut absent) = member("net/port-list", &[], unapplied, Applier::Plan);
        absent.presence = Presence::Absent;
        let baselines = BTreeMap::from([(key.clone(), absent)]);
        let create = [Edit::Add {
            key,
            fields: BTreeMap::new(),
        }];
        let preview = crate::appliance::preview(&baselines, &create, None);
        assert_eq!(preview.blockers[0].code, code);
    }
}

#[test]
fn a_change_of_a_schedule_of_the_firewall_adds_one_apply() {
    let kind = "security/firewall/schedule";
    let old = [("daily-hour-start", text("old"))];
    let (key, member) = member(kind, &old, Unapplied::No, Applier::Device);
    let baselines = BTreeMap::from([(key.clone(), member)]);
    let edits = [set(&key, "daily-hour-start", text("8:00"))];
    let rest_steps = rest_units(&baselines, &edits);
    assert_eq!(
        rest_steps[0].steps[0].native(),
        r#"PATCH /mgmt/tm/security/firewall/schedule/~P~x {"dailyHourStart":"8:00"}"#
    );
    let tmsh_steps = tmsh_units(&baselines, &edits).unwrap();
    assert_eq!(
        tmsh_steps[0].steps[0].native(),
        "modify security firewall schedule /P/x { daily-hour-start 8:00 }"
    );
    for units in [rest_steps, tmsh_steps] {
        assert_eq!(units.len(), 2);
        assert_eq!(units[1].route, crate::codec::firewall::ROUTE);
    }
}

#[test]
fn a_schedule_that_has_the_time_already_needs_no_step() {
    let kind = "security/firewall/schedule";
    let now = [("daily-hour-start", text("9:00"))];
    let (key, member) = member(kind, &now, Unapplied::No, Applier::Device);
    let baselines = BTreeMap::from([(key.clone(), member)]);
    let edits = [set(&key, "daily-hour-start", text("09:00"))];
    assert_eq!(rest_units(&baselines, &edits), []);
}

#[test]
fn on_demand_mode_and_a_schedule_are_refused_together() {
    let mode = |word| {
        let fields = [("mode", text(word))];
        present("security/firewall/on-demand-compilation", "", &fields)
    };
    let (key, schedule) = present("security/firewall/schedule", "/P/sc", &[]);
    let mut absent = schedule.clone();
    absent.presence = Presence::Absent;
    let create = Edit::Add {
        key: key.clone(),
        fields: BTreeMap::new(),
    };
    let refused = |baselines: [(ObjectRef, Observation); 2], edits: &[Edit]| {
        let preview = crate::appliance::preview(&baselines.into(), edits, None);
        let blockers = preview.blockers.iter();
        blockers
            .filter(|b| b.code == "bigip.firewall.schedule")
            .map(|b| b.message.clone())
            .collect::<Vec<_>>()
    };
    let new = refused(
        [mode("enabled"), (key.clone(), absent.clone())],
        std::slice::from_ref(&create),
    );
    assert_eq!(new.len(), 1);
    assert!(new[0].contains("/P/sc cannot be created"), "{new:?}");
    let automatic = [mode("disabled"), (key.clone(), absent)];
    assert_eq!(refused(automatic, &[create]), Vec::<String>::new());

    let on = set(&mode("").0, "mode", text("enabled"));
    let there = || [mode("disabled"), (key.clone(), schedule.clone())];
    let turned = refused(there(), std::slice::from_ref(&on));
    assert_eq!(
        turned,
        ["the firewall cannot compile on demand while a schedule exists; delete /P/sc first"]
    );
    let delete = Edit::Delete { key: key.clone() };
    assert_eq!(refused(there(), &[on, delete]), Vec::<String>::new());
}
