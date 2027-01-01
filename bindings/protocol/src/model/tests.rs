// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde_json::{Value as Json, json};

use super::*;
use std::sync::Arc;

use bigip_adaptor::{Bound, Read, codec::archive::ArchiveCodec};
use bigip_control::{Call, transport::file::Bytes};

const TEXT: &str = include_str!("../../../../fixtures/objects/checkout.conf");
/// The result that every binding must give for [`changes`].
const EXPECTED: &str = include_str!("../../../../fixtures/objects/changes.json");

fn view() -> View {
    let bytes = Bytes::new("bigip.conf", TEXT.as_bytes().to_vec());
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(Arc::new(bytes))));
    let read = Read::kind("ltm virtual").whole();
    bigip_adaptor::load(&Call::new(), "east", &codec, &read).unwrap()
}

fn at(view: &View, kind: &str, name: &str) -> usize {
    let mut objects = view.objects();
    let is_it = |o: &bigip_object::Object<'_>| o.kind().as_str() == kind && o.name() == Some(name);
    objects.position(|object| is_it(&object)).unwrap()
}

/// The tests of each binding make the same changes.
fn changes(view: &View) -> Vec<Json> {
    let pool = |name| at(view, "ltm pool", name);
    let [blue, green] = ["/Shop/blue", "/Shop/green"].map(pool);
    let server = at(view, "ltm virtual", "/Shop/checkout");
    let spare = at(view, "ltm virtual", "/Shop/checkout_v6");
    let canary = view.objects().count();
    vec![
        json!({"edit": "rename", "object": blue, "name": "/Shop/blue-old"}),
        json!({"edit": "rename", "object": green, "name": "/Shop/green-live"}),
        json!({"edit": "rename", "object": at(view, "ltm node", "/Common/web1"), "name": "/Common/web1-a"}),
        json!({"edit": "link", "object": server, "field": "default-pool", "targets": [green]}),
        json!({"edit": "set", "object": server, "field": "description", "value": "Moved to green"}),
        json!({"edit": "link", "object": spare, "field": "default-pool", "targets": [blue]}),
        json!({"edit": "set", "object": spare, "field": "enabled", "value": true}),
        json!({"edit": "set", "object": at(view, "ltm pool members", "/Common/web2:8443"), "field": "ratio", "value": 5}),
        json!({"edit": "clear", "object": blue, "field": "description"}),
        json!({"edit": "add", "kind": "ltm/pool", "name": "/Shop/canary"}),
        json!({"edit": "add_part", "owner": canary, "kind": "ltm pool members", "named_after": at(view, "ltm node", "/Shop/v6"), "port": 8443}),
        json!({"edit": "set", "object": canary + 1, "field": "ratio", "value": 1}),
        json!({"edit": "delete", "object": pool("/Shop/images")}),
        json!({"edit": "reviewed", "object": at(view, "ltm policy", "/Shop/paths")}),
        json!({"edit": "reviewed", "object": at(view, "ltm rule", "/Shop/route")}),
    ]
}

fn run(view: &View, edits: &[Json]) -> Result<Json, Failure> {
    let preview = json!({"move": ["ltm node"], "temporary": ".tmp"});
    draft(json!({"view": ViewMessage::new(view), "edits": edits, "preview": preview}))
}

#[test]
fn a_message_keeps_the_time_of_the_oldest_answer() {
    let time = UNIX_EPOCH + Duration::from_millis(1_767_225_600_123);
    let read = |message: Json| {
        let message: ViewMessage = serde_json::from_value(message).unwrap();
        message.view(&bigip_adaptor::schema()).unwrap().read_at()
    };
    let mut message = serde_json::to_value(ViewMessage::new(&view().with_read_at(time))).unwrap();
    assert_eq!(read(message.clone()), Some(time));
    // An earlier version of the library does not send the time.
    message.as_object_mut().unwrap().remove("read_at_ms");
    assert_eq!(read(message), None);
}

/// An object with nested blocks, one of them in another one.
#[test]
fn a_nested_block_survives_the_journey_and_its_link_is_a_link_of_the_object() {
    let text = "ltm pool /Shop/last { }\n\
        ltm profile http /Shop/proxy {\n    \
            app-service none\n    \
            explicit-proxy {\n        \
                dns-resolver /Shop/names\n        \
                enabled yes\n    \
            }\n    \
            proxy-type explicit\n}\n\
        net dns-resolver /Shop/names { }\n";
    let bytes = Bytes::new("bigip.conf", text.as_bytes().to_vec());
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(Arc::new(bytes))));
    let read = Read::all_of(["ltm/profile/http", "net/dns-resolver", "ltm/pool"]).whole();
    let view = bigip_adaptor::load(&Call::new(), "east", &codec, &read).unwrap();
    let message = ViewMessage::new(&view);
    let json = serde_json::to_value(&message).unwrap();
    assert_ne!(json["blocks"].as_array().unwrap().len(), 0);
    assert_eq!(
        json["objects"].as_array().unwrap().len(),
        view.objects().count()
    );

    let back: ViewMessage = serde_json::from_value(json.clone()).unwrap();
    let again = back.view(bigip_adaptor::schema()).unwrap();
    assert_eq!(ViewMessage::new(&again), message);

    let profile = at(&view, "ltm profile http", "/Shop/proxy");
    let resolver = at(&view, "net dns-resolver", "/Shop/names");
    let links = &json["objects"][profile]["links"];
    let link = json!({"field": "explicit-proxy.dns-resolver", "to": resolver, "in_block": true});
    assert!(links.as_array().unwrap().contains(&link), "{links}");

    // A draft counts only the objects, and one change is one step.
    let added = view.objects().count();
    let pool = at(&view, "ltm pool", "/Shop/last");
    let edits = [
        json!({"edit": "set", "object": pool, "field": "description", "value": "new"}),
        json!({"edit": "add", "kind": "ltm pool", "name": "/Shop/next"}),
        json!({"edit": "set", "object": added, "field": "description", "value": "next"}),
        json!({"edit": "delete", "object": profile}),
    ];
    let state = run(&view, &edits).unwrap();
    assert_eq!(state["removed"], json!([profile]), "{state}");
    let changed: Vec<_> = state["changed"].as_object().unwrap().keys().collect();
    assert_eq!(changed, [&pool.to_string(), &added.to_string()], "{state}");
    assert_eq!(
        state["preview"]["steps"].as_array().unwrap().len(),
        3,
        "{state}"
    );
}

#[test]
fn a_view_survives_the_journey() {
    let view = view();
    let message = ViewMessage::new(&view);
    let text = serde_json::to_string(&message).unwrap();
    let back: ViewMessage = serde_json::from_str(&text).unwrap();
    assert_eq!(back, message);
    let again = back.view(bigip_adaptor::schema()).unwrap();
    assert_eq!(ViewMessage::new(&again), message);
    // The message must not contain code or the text of unknown fields, but only
    // the names in them, such as the strategy that a policy links to.
    assert!(!text.contains("HTTP_REQUEST"));
    assert!(!text.contains("strategy /Common/first-match"));
}

#[test]
fn the_shared_changes_give_the_expected_steps() {
    let view = view();
    let state = run(&view, &changes(&view)).unwrap();
    assert_eq!(state["refusals"], json!([]));
    assert_eq!(
        state["preview"],
        serde_json::from_str::<Json>(EXPECTED).unwrap()
    );
    // The draft renames only the node, and the name of the member follows it.
    let member = at(&view, "ltm pool members", "/Common/web1:8443").to_string();
    let member = &state["changed"][member];
    assert_eq!(member["name"], "/Common/web1-a:8443");
    assert_eq!(
        member["destination"],
        json!({"ip": "10.3.29.10", "port": 8443})
    );
    assert_eq!(
        state["removed"],
        json!([at(&view, "ltm pool", "/Shop/images")])
    );
}

#[test]
fn an_old_name_in_code_stops_the_plan() {
    let view = view();
    let mut edits = changes(&view);
    edits.pop();
    let blocked = &run(&view, &edits).unwrap()["preview"]["blocked"];
    assert_eq!(blocked["reason"], "still_named");
    assert_eq!(blocked["objects"][0]["name"], "/Shop/route");
}

#[test]
fn a_native_draft_gives_the_same_answer() {
    let view = view();
    let mut draft = ObjectDraft::new(&view);
    for edit in changes(&view) {
        draft.apply(serde_json::from_value(edit).unwrap()).unwrap();
    }
    let allowed = Allowed {
        move_kinds: vec!["ltm node".into()],
        temporary: None,
    };
    assert_eq!(
        draft.preview(&allowed),
        serde_json::from_str::<Json>(EXPECTED).unwrap()
    );
}

#[test]
fn a_refused_result_says_what_is_in_the_way() {
    let view = view();
    let (images, web2) = (
        at(&view, "ltm pool", "/Shop/images"),
        at(&view, "ltm node", "/Common/web2"),
    );
    let edits = [images, web2].map(|object| json!({"edit": "delete", "object": object}));
    let state = run(&view, &edits).unwrap();
    let refusals = state["refusals"].as_array().unwrap();
    let reasons: Vec<_> = refusals.iter().map(|refusal| &refusal["reason"]).collect();
    assert_eq!(reasons, ["in_use", "may_be_in_use"]);
    assert_eq!(
        refusals[0]["users"][0]["object"]["parent"]["name"],
        "/Shop/blue"
    );
    assert_eq!(refusals[1]["users"][0]["object"]["name"], "/Shop/paths");
    assert_eq!(state["preview"]["blocked"]["reason"], "refused");
}

#[test]
fn a_review_does_not_permit_a_delete_that_an_action_of_a_policy_stops() {
    let view = view();
    let state = run(
        &view,
        &[
            json!({"edit": "delete", "object": at(&view, "ltm virtual", "/Shop/idle")}),
            json!({"edit": "reviewed", "object": at(&view, "ltm policy", "/Shop/paths")}),
        ],
    )
    .unwrap();
    let refusals = state["refusals"].as_array().unwrap();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0]["reason"], "in_use");
    let user = refusals[0]["users"][0]["object"].to_string();
    assert!(user.contains("/Shop/paths"), "{user}");
}

#[test]
fn an_edit_that_is_not_accepted_changes_nothing() {
    let view = view();
    let server = at(&view, "ltm virtual", "/Shop/checkout");
    let mut draft = ObjectDraft::new(&view);
    let before = draft.state();
    for edit in [
        json!({"edit": "link", "object": server, "field": "default-pool", "targets": [server]}),
        json!({"edit": "set", "object": server, "field": "destination", "value": "nowhere"}),
        json!({"edit": "set", "object": server, "field": "pool", "value": "/Shop/green"}),
        json!({"edit": "rename", "object": server, "name": "checkout"}),
        json!({"edit": "delete", "object": 10_000}),
    ] {
        let error = draft.apply(serde_json::from_value(edit.clone()).unwrap());
        assert!(error.is_err(), "{edit}");
    }
    assert_eq!(draft.state(), before);
    let destination = json!({"ip": "10.2.0.11", "route_domain": 5, "port": 443});
    for value in [json!("10.2.0.11%5:443"), destination.clone()] {
        let edit = json!({"edit": "set", "object": server, "field": "destination", "value": value});
        draft.apply(serde_json::from_value(edit).unwrap()).unwrap();
        let state = draft.state();
        let changed = &state["changed"][server.to_string()];
        assert_eq!(changed["values"]["destination"], destination);
    }
}

#[test]
fn a_broken_message_is_refused() {
    let view = view();
    let mut message = serde_json::to_value(ViewMessage::new(&view)).unwrap();
    message["objects"][0]["links"] = json!([{"field": "node", "to": 10_000}]);
    let error = draft(json!({"view": message, "edits": []})).unwrap_err();
    assert_eq!(error.code, Code::InvalidRequest);
}

#[test]
fn a_view_carries_the_digest_of_its_catalogue_and_a_draft_must_match_it() {
    let view = view();
    let message = serde_json::to_value(ViewMessage::new(&view)).unwrap();
    let digest = message["catalogue"].as_str().unwrap().to_owned();
    assert_eq!(
        Some(digest.as_str()),
        bigip_adaptor::schema().digest.as_deref()
    );
    assert!(digest.starts_with("sha256:"), "{digest}");
    let mut other = message.clone();
    other["catalogue"] = json!("sha256:0");
    let failure = super::draft(json!({"view": other, "edits": []})).unwrap_err();
    assert!(
        failure.to_string().contains("catalogue sha256:0"),
        "{failure}"
    );
}
