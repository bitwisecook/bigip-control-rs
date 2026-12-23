// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Runs each plan on a model of the device, and compares the result with the
//! draft.

mod device;

use std::collections::BTreeMap;

use bigip_conf_tree::ltm::{self, MEMBER, NODE, POOL, RULE, VIRTUAL};
use bigip_control::{
    Call, DraftPreview, Read,
    blocking::{Adaptor, Providers},
    driver::archive::ArchiveDriver,
    order::{Blocked, Plan, Rules, Step},
    transport::Connection,
};
use bigip_object::{
    Coverage, Draft, Field, Form, Handle, Input, Kind, KindSchema, ObjectRef, Schema, View,
};
use device::{Device, run};

const COPY: Rules = Rules {
    can_move: &|_| false,
    temporary: None,
};

fn temporary(name: &str) -> String {
    format!("{name}_moving")
}

fn view(inputs: Vec<Input>) -> View {
    View::build("lab", &ltm::schema(), Coverage::Everything, inputs).unwrap()
}

fn checkout() -> View {
    let pool = |name: &str, member: &str| {
        Input::new(POOL, name)
            .word("monitor", "/A/up")
            .part(Input::new(MEMBER, member).word("ratio", "1"))
    };
    view(vec![
        Input::new(VIRTUAL, "/A/checkout")
            .word("destination", "/A/10.0.0.1:443")
            .word("default-pool", "/A/blue"),
        pool("/A/blue", "/A/web1:80"),
        pool("/A/green", "/A/web2:80"),
        Input::new(NODE, "/A/web1").word("address", "10.0.1.1"),
        Input::new(NODE, "/A/web2").word("address", "10.0.1.2"),
        Input::new("ltm monitor http", "/A/up"),
    ])
}

fn find(view: &View, kind: &str, name: &str) -> Handle {
    view.get(&ObjectRef::new(kind, name)).unwrap().into()
}

/// Runs the plan on the model of the device, and returns its steps as short
/// lines.
fn lines(draft: &Draft, rules: &Rules<'_>) -> Vec<String> {
    let plan = draft.preview_with(rules).unwrap();
    verify(draft, &plan).unwrap();
    let show = |step: &Step| match step {
        Step::Create {
            object, copy_of, ..
        } => match copy_of {
            Some(source) => format!("copy {source} to {object}"),
            None => format!("create {object}"),
        },
        Step::Move { object, to } => format!("move {object} to {to}"),
        Step::Change { object, settings } => {
            let fields: Vec<_> = settings.keys().map(|field| &**field).collect();
            format!("change {object} {}", fields.join(" "))
        }
        Step::Delete { object } => format!("delete {object}"),
    };
    plan.steps.iter().map(show).collect()
}

fn verify(draft: &Draft, plan: &Plan) -> Result<(), String> {
    let schema = draft.view().schema();
    let start = Device::of(draft.view(), schema);
    let start = start.with_code(draft.view(), |id| draft.is_reviewed(id));
    let end = run(&start, &plan.steps)?;
    let want = Device::of(draft, schema);
    if end.holds_the_same(&want) {
        Ok(())
    } else {
        Err(format!("wrong result\nwant {want:#?}\ngot {end:#?}"))
    }
}

#[test]
fn an_archive_draft_previews_changes_without_a_write_route() {
    let text = include_bytes!("../../../../fixtures/objects/checkout.conf");
    let archive = ArchiveDriver::new(Connection::bytes("checkout.scf", text.to_vec()));
    let adaptor = Adaptor::open([("offline", archive)], Providers::in_memory()).unwrap();
    let view = adaptor
        .device("offline")
        .unwrap()
        .load(&Call::new(), Read::kind("ltm pool").whole())
        .unwrap();
    let pool = view.get(&ObjectRef::new(POOL, "/Shop/blue")).unwrap();
    let before = pool.value("description").cloned();
    let mut draft = view.draft();
    draft.set(pool, "description", "Offline review").unwrap();
    let preview = draft.preview().unwrap();
    let [Step::Change { object, settings }] = preview.steps.as_slice() else {
        panic!("expected a single field change, got {:?}", preview.steps);
    };
    assert_eq!(object, &ObjectRef::new(POOL, "/Shop/blue"));
    assert_eq!(
        settings["description"].value,
        Some(bigip_control::Value::from("Offline review"))
    );
    assert_eq!(pool.value("description"), before.as_ref());
}

#[test]
fn users_go_before_what_they_use() {
    let view = checkout();
    let mut draft = view.draft();
    for (kind, name) in [
        ("ltm monitor http", "/A/up"),
        (NODE, "/A/web1"),
        (POOL, "/A/blue"),
        (POOL, "/A/green"),
        (VIRTUAL, "/A/checkout"),
    ] {
        draft.delete(find(&view, kind, name)).unwrap();
    }
    assert_eq!(
        lines(&draft, &COPY),
        [
            "delete ltm virtual /A/checkout",
            "delete ltm pool /A/green",
            "delete ltm pool /A/blue",
            "delete ltm node /A/web1",
            "delete ltm monitor http /A/up",
        ]
    );
}

#[test]
fn a_rename_copies_or_moves() {
    let view = checkout();
    let mut draft = view.draft();
    let pool = find(&view, POOL, "/A/blue");
    draft.rename(&pool, "/A/azure").unwrap();
    assert_eq!(
        lines(&draft, &COPY),
        [
            "copy ltm pool /A/blue to ltm pool /A/azure",
            "change ltm virtual /A/checkout default-pool",
            "delete ltm pool /A/blue",
        ]
    );
    let moves = Rules {
        can_move: &|_| true,
        temporary: None,
    };
    assert_eq!(
        lines(&draft, &moves),
        ["move ltm pool /A/blue to ltm pool /A/azure"]
    );
    draft.rename(&pool, "/A/blue").unwrap();
    assert_eq!(draft.preview(), Ok(Plan::default()));
}

#[test]
fn a_swap_needs_a_temporary_name() {
    let view = checkout();
    let mut draft = view.draft();
    let (blue, green) = (find(&view, POOL, "/A/blue"), find(&view, POOL, "/A/green"));
    draft.rename(&blue, "/A/green").unwrap();
    draft.rename(&green, "/A/blue").unwrap();
    assert!(matches!(
        draft.preview(),
        Err(Blocked::NeedsTemporaryName(names)) if names.len() == 2
    ));
    let rules = Rules {
        can_move: &|_| true,
        temporary: Some(&temporary),
    };
    assert_eq!(
        lines(&draft, &rules),
        [
            "move ltm pool /A/blue to ltm pool /A/blue_moving",
            "move ltm pool /A/green to ltm pool /A/blue",
            "move ltm pool /A/blue_moving to ltm pool /A/green",
        ]
    );
}

#[test]
fn two_objects_cannot_share_an_address_even_briefly() {
    let view = checkout();
    let server = find(&view, VIRTUAL, "/A/checkout");
    // A copy has the same address as the original, and BIG-IP refuses that.
    let mut draft = view.draft();
    draft.rename(&server, "/A/shop").unwrap();
    assert!(matches!(draft.preview(), Err(Blocked::CannotCoexist(_))));
    // A new virtual must wait for the address of the old one.
    let mut draft = view.draft();
    let new = draft.add(VIRTUAL, "/A/a-new-one").unwrap();
    let end = view.get(&ObjectRef::new(VIRTUAL, "/A/checkout")).unwrap();
    for (field, value) in end.values() {
        draft.set(&new, field, value.clone()).unwrap();
    }
    draft.delete(&server).unwrap();
    assert_eq!(
        lines(&draft, &COPY),
        [
            "delete ltm virtual /A/checkout",
            "create ltm virtual /A/a-new-one"
        ]
    );
}

#[test]
fn a_replaced_object_is_changed_in_place() {
    let view = checkout();
    let mut draft = view.draft();
    let server = find(&view, VIRTUAL, "/A/checkout");
    draft.delete(find(&view, POOL, "/A/blue")).unwrap();
    let blue = draft.add(POOL, "/A/blue").unwrap();
    draft.set(&blue, "description", "rebuilt").unwrap();
    draft.link(&server, "default-pool", [&blue]).unwrap();
    assert_eq!(
        lines(&draft, &COPY),
        [
            "change ltm pool /A/blue description monitor",
            "delete ltm pool /A/blue members /A/web1:80",
        ]
    );
    // An address is fixed, and a new node in its place interrupts the users.
    let mut draft = view.draft();
    let node = find(&view, NODE, "/A/web1");
    let address: bigip_object::Address = "10.0.1.9".parse().unwrap();
    draft.set(&node, "address", address).unwrap();
    assert!(matches!(
        draft.preview(),
        Err(Blocked::OnlyAtCreation { .. })
    ));
}

/// A default that the program gives is in the create. One that the schema gives is
/// not, because BIG-IP takes it from the parent of a profile.
#[test]
fn a_create_keeps_a_given_default() {
    let view = checkout();
    let mut draft = view.draft();
    let pool = draft.add(POOL, "/A/red").unwrap();
    for (node, ratio) in [("/A/web1", Some(1)), ("/A/web2", None)] {
        let node = find(&view, NODE, node);
        let member = draft.add_part(&pool, MEMBER, node, 80).unwrap();
        if let Some(ratio) = ratio {
            draft.set(&member, "ratio", ratio).unwrap();
        }
    }
    let plan = draft.preview().unwrap();
    verify(&draft, &plan).unwrap();
    let with_ratio: Vec<_> = plan
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Create {
                object, settings, ..
            } => settings
                .get("ratio")
                .map(|_| object.name.as_deref().unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(with_ratio, ["/A/web1:80"]);
}

#[test]
fn an_old_name_in_text_stops_a_rename() {
    let mut rule = Input::new(RULE, "/A/route");
    rule.code = Some("when HTTP_REQUEST { pool blue }".into());
    let mut policy = Input::new("ltm policy", "/A/paths");
    policy.unread = vec!["forward select pool /A/green".into()];
    let pools = ["/A/blue", "/A/green"].map(|name| Input::new(POOL, name));
    let view = view([pools.into(), vec![rule, policy]].concat());
    let moves = Rules {
        can_move: &|_| true,
        temporary: None,
    };
    let users = |draft: &Draft, rules: &Rules<'_>| match draft.preview_with(rules) {
        Err(Blocked::StillNamed(reviews)) => {
            let users = reviews.iter().map(|review| review.user.to_string());
            users.collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    // BIG-IP refuses to move or delete a pool that an iRule names.
    let mut draft = view.draft();
    let blue = find(&view, POOL, "/A/blue");
    draft.rename(blue, "/A/azure").unwrap();
    assert_eq!(users(&draft, &COPY), ["ltm rule /A/route"]);
    assert_eq!(users(&draft, &moves), ["ltm rule /A/route"]);
    draft.reviewed(find(&view, RULE, "/A/route")).unwrap();
    let plan = draft.preview().unwrap();
    assert_eq!(plan.review[0].new.to_string(), "ltm pool /A/azure");
    // A move updates a policy. After a copy, the policy still has the old name.
    let mut draft = view.draft();
    let green = find(&view, POOL, "/A/green");
    draft.rename(green, "/A/olive").unwrap();
    assert_eq!(users(&draft, &COPY), ["ltm policy /A/paths"]);
    assert_eq!(
        lines(&draft, &moves),
        ["move ltm pool /A/green to ltm pool /A/olive"]
    );
}

#[test]
fn a_copy_needs_proof_that_nothing_else_uses_the_original() {
    let pools = vec![Input::new(POOL, "/A/blue")];
    let some = Coverage::Kinds([VIRTUAL, POOL, RULE].map(Kind::new).into());
    let view = View::build("lab", &ltm::schema(), some, pools).unwrap();
    let mut draft = view.draft();
    let blue = find(&view, POOL, "/A/blue");
    draft.rename(blue, "/A/azure").unwrap();
    assert!(matches!(draft.preview(), Err(Blocked::NotProved(_))));
    let moves = Rules {
        can_move: &|_| true,
        temporary: None,
    };
    assert_eq!(
        lines(&draft, &moves),
        ["move ltm pool /A/blue to ltm pool /A/azure"]
    );
}

#[test]
fn code_goes_before_what_it_names() {
    let mut rule = Input::new(RULE, "/A/route");
    rule.code = Some("when HTTP_REQUEST { pool blue }".into());
    let server = Input::new(VIRTUAL, "/A/web").list("rules", ["/A/route"]);
    let view = view(vec![Input::new(POOL, "/A/blue"), rule, server]);
    let mut draft = view.draft();
    let (rule, server) = (
        find(&view, RULE, "/A/route"),
        find(&view, VIRTUAL, "/A/web"),
    );
    draft.delete(find(&view, POOL, "/A/blue")).unwrap();
    draft.clear(&server, "rules").unwrap();
    draft.delete(&rule).unwrap();
    assert_eq!(
        lines(&draft, &COPY),
        [
            "change ltm virtual /A/web rules",
            "delete ltm rule /A/route",
            "delete ltm pool /A/blue",
        ]
    );
    // BIG-IP resolves short names only in code that is in use.
    let mut draft = view.draft();
    draft
        .rename(find(&view, POOL, "/A/blue"), "/A/azure")
        .unwrap();
    draft.clear(&server, "rules").unwrap();
    draft.reviewed(&rule).unwrap();
    assert_eq!(lines(&draft, &COPY)[0], "change ltm virtual /A/web rules");
}

#[test]
fn a_draft_that_is_not_valid_has_no_plan() {
    let view = checkout();
    let mut draft = view.draft();
    draft.delete(find(&view, POOL, "/A/blue")).unwrap();
    assert!(matches!(draft.preview(), Err(Blocked::Refused(_))));
}

/// A fixed seed makes each failure repeatable.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).unwrap()
    }

    fn pick<'t, T>(&mut self, from: &'t [T]) -> Option<&'t T> {
        (!from.is_empty()).then(|| &from[self.below(from.len())])
    }
}

const NAMES: [&str; 5] = ["/A/a", "/A/b", "/A/c", "/A/d", "/A/e"];
const LINKS: [&str; 3] = ["f0", "f1", "list"];
const RULES: [&str; 2] = ["/A/r1", "/A/r2"];

/// All kinds can link to each other, which BIG-IP does not let them do. This
/// makes more loops.
fn tangled(unique: bool) -> Schema {
    let outside: Vec<_> = [POOL, VIRTUAL, NODE].map(Kind::new).into();
    let mut all = outside.clone();
    all.push(Kind::new(MEMBER));
    let kind = |name: &str, targets: &[Kind]| {
        let link = || Form::Link(targets.to_vec());
        KindSchema::new(name)
            .field(Field::new("text", Form::Text))
            .field(Field::new("address", Form::Address))
            .field(Field::new("f0", link()))
            .field(Field::new("f1", link()))
            .field(Field::new("list", Form::Links(targets.to_vec())))
    };
    let rules = Field::new("rules", Form::Links(vec![Kind::new(RULE)]));
    let mut rule = KindSchema::new(RULE);
    rule.code = Some("code".into());
    let mut member = KindSchema::new(MEMBER)
        .field(Field::new("node", Form::link(NODE)))
        .field(Field::new("text", Form::Text));
    member.named_after = Some("node".into());
    let with_address = |kind: KindSchema| {
        if unique {
            kind.unique(&["address"])
        } else {
            kind
        }
    };
    let members = Field::new("members", Form::Parts(Kind::new(MEMBER)));
    Schema::new([
        kind(POOL, &all).field(members),
        with_address(kind(VIRTUAL, &all)).field(rules),
        rule,
        with_address(kind(NODE, &outside)),
        member,
    ])
}

fn address(random: &mut Random) -> String {
    format!("10.0.0.{}", random.below(4))
}

fn random_view(random: &mut Random, schema: &Schema) -> View {
    let mut names = vec![];
    for _ in 0..2 + random.below(6) {
        let kind = [POOL, VIRTUAL, NODE][random.below(3)];
        let name = NAMES[random.below(5)];
        if !names.contains(&(kind, name)) {
            names.push((kind, name));
        }
    }
    let mut addresses = vec![];
    let mut inputs = vec![];
    for &(kind, name) in &names {
        let mut input = Input::new(kind, name).word("text", ["x", "y"][random.below(2)]);
        let address = address(random);
        if kind != POOL && random.below(2) == 0 && !addresses.contains(&(kind, address.clone())) {
            input = input.word("address", &address);
            addresses.push((kind, address));
        }
        for field in LINKS {
            if random.below(4) == 0 {
                // The kind of a target comes from its name, so the first match
                // is sufficient.
                let (_, target) = names[random.below(names.len())];
                input = if field == "list" {
                    let (_, other) = names[random.below(names.len())];
                    input.list(field, [target, other])
                } else {
                    input.word(field, target)
                };
            }
        }
        if kind == POOL {
            let mut members = vec![];
            for _ in 0..random.below(4) {
                let name = format!("{}:{}", NAMES[random.below(5)], 80 + random.below(2));
                if !members.contains(&name) {
                    input = input.part(Input::new(MEMBER, &name).word("text", "m"));
                    members.push(name);
                }
            }
        }
        if kind == VIRTUAL && random.below(3) == 0 {
            input = input.list("rules", [RULES[random.below(2)]]);
        }
        inputs.push(input);
    }
    for name in RULES {
        if random.below(3) > 0 {
            continue;
        }
        let mut rule = Input::new(RULE, name);
        rule.code = Some(format!("pool {}", &NAMES[random.below(5)][3 * random.below(2)..]).into());
        inputs.push(rule);
    }
    View::build("random", schema, Coverage::Everything, inputs).unwrap()
}

fn random_draft(random: &mut Random, view: &View) -> Draft {
    let mut draft = view.draft();
    let mut objects: Vec<Handle> = view.objects().map(Into::into).collect();
    for _ in 0..=random.below(7) {
        objects.retain(|object| draft.entry(object).is_ok());
        let kind_of = |object: &Handle| draft.entry(object).unwrap().kind().as_str().to_owned();
        let of_kind = |kind: &str| -> Vec<Handle> {
            let found = objects.iter().filter(|object| kind_of(object) == kind);
            found.cloned().collect()
        };
        let (pools, nodes) = (of_kind(POOL), of_kind(NODE));
        let Some(object) = random.pick(&objects).cloned() else {
            break;
        };
        // The draft refuses some edits, such as a link to the wrong kind. The
        // test ignores that.
        match random.below(12) {
            0..=2 => drop(draft.rename(&object, NAMES[random.below(5)])),
            3 => {
                if random.below(2) == 0 {
                    let users = objects.clone();
                    for user in users.iter().filter(|_| random.below(3) > 0) {
                        for field in LINKS {
                            drop(draft.clear(user, field));
                        }
                    }
                }
                draft.delete(&object).unwrap();
            }
            4 => {
                let kind = [POOL, VIRTUAL, NODE][random.below(3)];
                let added = draft.add(kind, NAMES[random.below(5)]).unwrap();
                draft.set(&added, "text", "new").unwrap();
                if random.below(2) == 0 {
                    drop(draft.link(&object, "f0", [&added]));
                }
                if random.below(3) == 0 {
                    drop(draft.link(&added, "f1", [&object]));
                }
                objects.push(added);
            }
            5 | 6 => {
                let field = LINKS[random.below(3)];
                let target = random.pick(&objects).unwrap();
                drop(draft.link(&object, field, [target]));
            }
            7 => {
                if let (Some(pool), Some(node)) = (random.pick(&pools), random.pick(&nodes)) {
                    let port = 80 + u16::try_from(random.below(2)).unwrap();
                    let member = draft.add_part(pool, MEMBER, node, port).unwrap();
                    if random.below(3) == 0 {
                        drop(draft.link(&object, "f1", [&member]));
                    }
                    objects.push(member);
                }
            }
            8 => {
                let address: bigip_object::Address = address(random).parse().unwrap();
                drop(draft.set(&object, "address", address));
            }
            9 => {
                let alike = of_kind(&kind_of(&object));
                let other = random.pick(&alike).unwrap();
                swap(&mut draft, &object, other, random.below(2) == 0);
            }
            10 => {
                if let Some(rule) = random.pick(&of_kind(RULE)) {
                    match random.below(3) {
                        0 => draft.reviewed(rule).unwrap(),
                        1 => of_kind(VIRTUAL).iter().for_each(|user| {
                            draft.clear(user, "rules").unwrap();
                        }),
                        _ => draft.delete(rule).unwrap(),
                    }
                }
            }
            _ if random.below(3) == 0 => drop(draft.clear(&object, "text")),
            _ => drop(draft.set(&object, "text", "changed")),
        }
    }
    draft
}

fn swap(draft: &mut Draft, one: &Handle, two: &Handle, names: bool) {
    let name = |object| Some(draft.entry(object).unwrap().name()?.into_owned());
    let address = |object| draft.entry(object).unwrap().value("address").cloned();
    if names {
        if let (Some(first), Some(second)) = (name(one), name(two)) {
            drop(
                draft
                    .rename(one, &second)
                    .and_then(|()| draft.rename(two, &first)),
            );
        }
    } else if let (Some(first), Some(second)) = (address(one), address(two)) {
        draft.set(one, "address", second).unwrap();
        draft.set(two, "address", first).unwrap();
    }
}

/// `BIGIP_ORDER_RUNS` sets the number of runs.
#[test]
fn random_drafts_end_as_they_say() {
    let runs = std::env::var("BIGIP_ORDER_RUNS");
    let runs = runs.map_or(40_000, |runs| runs.parse().unwrap());
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for run in 0..runs {
        let (can_move, unique) = (run % 2 == 0, run % 4 > 1);
        let schema = tangled(unique);
        let view = random_view(&mut random, &schema);
        let draft = random_draft(&mut random, &view);
        let rules = Rules {
            can_move: &|kind| can_move && kind.as_str() != MEMBER,
            temporary: Some(&temporary),
        };
        let result = match draft.preview_with(&rules) {
            Err(Blocked::Refused(_)) => "refused by the check",
            Err(Blocked::CannotCoexist(_)) => {
                assert!(unique && !can_move);
                "blocked: cannot coexist"
            }
            Err(Blocked::StillNamed(reviews)) => {
                assert!(
                    reviews
                        .iter()
                        .all(|review| review.user.kind.as_str() == RULE)
                );
                "blocked: still named in code"
            }
            Err(Blocked::ValuesInLoop(objects)) => {
                assert!(unique && objects.len() > 1, "{run}: {objects:?}");
                "blocked: values in a loop"
            }
            Err(other) => panic!("{run}: {other}"),
            Ok(plan) => {
                if let Err(error) = verify(&draft, &plan) {
                    panic!("run {run}: {error}\n{view:?}\n{plan:#?}");
                }
                *seen.entry("steps").or_default() += plan.steps.len();
                if format!("{plan:?}").contains("_moving") {
                    *seen.entry("needed a temporary name").or_default() += 1;
                }
                "ran"
            }
        };
        *seen.entry(result).or_default() += 1;
    }
    println!("{runs} random drafts: {seen:#?}");
    // Without this, a change to the random data can skip a case and no test
    // fails.
    for case in [
        "ran",
        "refused by the check",
        "blocked: cannot coexist",
        "blocked: still named in code",
        "blocked: values in a loop",
        "needed a temporary name",
    ] {
        assert!(seen.get(case).is_some_and(|&n| n > 20), "{case}: {seen:?}");
    }
}
