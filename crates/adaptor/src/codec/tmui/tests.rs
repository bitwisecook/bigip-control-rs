// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmui codec against a simulated Configuration utility: the login, the
//! list, create and properties pages of the metadata formats of PEM, their
//! forms, and a connection that drops after a post.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

use std::collections::BTreeMap;
use std::sync::Mutex;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_tmui::Credentials;
use bigip_object::{ObjectRef, Observation, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

use super::*;
use crate::Source as _;
use crate::port::{ChangeSet, Outcome, Proof, Receipt, Recorder};

const KIND: &str = "pem/sfc/metadata-format";
const PAGES: &str = "/tmui/Control/jspmap/tmui/pem/sfc/metadata_format/";

#[derive(Default)]
struct Device {
    /// Each format: its description and definition.
    formats: BTreeMap<String, (String, String)>,
    /// The next post: applied before the drop, and the drop.
    drop: Option<bool>,
    /// The next post gets this message.
    refuse: Option<&'static str>,
    posts: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(std::sync::Arc<Mutex<Device>>);

fn reply(status: u16, headers: &[(&str, &str)], body: String) -> HttpReply {
    HttpReply {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.into_bytes(),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// The framework fields of every form of the GUI.
fn frame(handler: &str) -> String {
    format!(
        r#"<input type="hidden" name="_timenow" value="now"/>
<input type="submit" name="nosubmit" value=" " style="display:none"/>
<input type="hidden" name="handler" value="/tmui/pem/sfc/metadata_format/{handler}"/>
<input type="hidden" name="_bufvalue" value="tok="/>"#
    )
}

fn page(handler: &str, body: &str) -> String {
    format!(
        r#"<html><body><form name="myform" action="/tmui/Control/form" method="post">{}{body}</form></body></html>"#,
        frame(handler)
    )
}

fn decode(body: &[u8]) -> Vec<(String, String)> {
    form_urlencoded::parse(body).into_owned().collect()
}

impl Device {
    fn list(&self) -> String {
        let mut rows = String::new();
        for name in self.formats.keys() {
            let _ = write!(
                rows,
                r#"<tr><td><a href="properties.jsp?name={name}">{name}</a></td></tr>"#
            );
        }
        page(
            "list",
            &format!(
                r#"<table>{rows}</table><input type="submit" name="exit_button" value="Create..."/>"#
            ),
        )
    }

    fn properties(&self, name: &str) -> String {
        match self.formats.get(name) {
            Some((description, definition)) => page(
                "properties",
                &format!(
                    r#"<input type="hidden" name="name" value="{name}"/>
<input type="text" name="description" value="{d}"/><input type="hidden" name="description_before" value="{d}"/>
<textarea name="definition">
{def}</textarea>
<input type="submit" name="update" id="properties_update" value="Update"/>
<input type="submit" name="delete" value="Delete"/>"#,
                    d = escape(description),
                    def = escape(definition)
                ),
            ),
            None => "<html><body><div class=\"warning\">An error has occurred while trying to process your request.</div></body></html>".into(),
        }
    }

    fn create() -> String {
        page(
            "create",
            r#"<input type="text" name="name" value=""/><input type="hidden" name="name_required" value="1"/>
<input type="text" name="description" value=""/>
<textarea name="definition"></textarea>
<input type="checkbox" name="js_only" value="js_only"/>
<input type="submit" name="exit_button" value="Cancel"/>
<input type="submit" name="repeat" value="Repeat"/>
<input type="submit" name="finished" value="Finished"/>"#,
        )
    }

    fn post(&mut self, query: &str, fields: &[(String, String)]) -> String {
        self.posts.push(format!("{query} {fields:?}"));
        if let Some(message) = self.refuse.take() {
            return format!(r#"<html><body><div class="warning">{message}</div></body></html>"#);
        }
        let get = |name: &str| {
            fields
                .iter()
                .find(|(n, _)| n == name)
                .map_or_default(|(_, v)| v.clone())
        };
        let handler = get("handler");
        if handler.ends_with("/create") && fields.iter().any(|(n, _)| n == "finished") {
            self.formats.insert(
                format!("/Common/{}", get("name")),
                (get("description"), get("definition")),
            );
        } else if handler.ends_with("/properties") {
            let name = get("name");
            if fields.iter().any(|(n, _)| n == "delete") {
                self.formats.remove(&name);
            } else if fields.iter().any(|(n, _)| n == "update") {
                self.formats
                    .insert(name, (get("description"), get("definition")));
            }
        }
        "<html><body>saved</body></html>".into()
    }
}

impl HttpExchange for Fake {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut device = self.0.lock().expect("the device");
        let path = request.path.as_str();
        if path == bigip_driver_tmui::LOGIN {
            return Ok(reply(
                302,
                &[
                    ("Set-Cookie", "BIGIPAuthCookie=c; path=/"),
                    ("Location", "/"),
                ],
                String::new(),
            ));
        }
        if request
            .header_value("Cookie")
            .is_none_or(|c| !c.contains("BIGIPAuthCookie=c"))
        {
            return Ok(reply(
                302,
                &[("Location", "/tmui/login.jsp")],
                String::new(),
            ));
        }
        if let Some(rest) = path.strip_prefix(bigip_driver_tmui::FORM) {
            let fields = decode(&request.body);
            let query = rest.trim_start_matches('?').to_owned();
            return match device.drop.take() {
                Some(applied) => {
                    if applied {
                        device.post(&query, &fields);
                    } else {
                        device.posts.push(format!("{query} lost"));
                    }
                    Err(
                        Problem::new(Class::Unavailable, "bigip.transport.lost-reply", "lost")
                            .delivered(Delivery::MaybeDelivered),
                    )
                }
                None => Ok(reply(200, &[], device.post(&query, &fields))),
            };
        }
        let page = path.strip_prefix(PAGES).unwrap_or_default();
        let body = if page == "list.jsp" {
            device.list()
        } else if page == "create.jsp" {
            Device::create()
        } else if let Some(name) = page.strip_prefix("properties.jsp?name=") {
            device.properties(name)
        } else {
            return Ok(reply(404, &[], String::new()));
        };
        Ok(reply(200, &[], body))
    }
}

fn codec(fake: &Fake) -> TmuiCodec {
    let exchange: Arc<dyn HttpExchange> = Arc::new(fake.clone());
    TmuiCodec::new(TmuiDriver::new(
        exchange,
        Credentials {
            user: "gui-test".into(),
            password: "dummy".into(),
        },
    ))
}

/// The source of the readback: the tmui codec alone.
struct Src(TmuiCodec);

impl crate::Source for Src {
    fn identity(&self, _call: &Call) -> Result<crate::DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.test.identity",
            "none",
        ))
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: BTreeMap::new(),
            source: "tmui".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        self.0.read_into(call, plan, &mut batch)?;
        Ok(batch)
    }
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().expect("the receipts").push(receipt.clone());
        Ok(())
    }
}

fn key(name: &str) -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), name)
}

fn baselines(fake: &Fake, keys: &[ObjectRef]) -> Vec<Observation> {
    let view = crate::read_codec(
        &Call::new(),
        "lab",
        &Src(codec(fake)),
        &crate::Read::keys(keys.to_vec()),
    )
    .expect("the read");
    keys.iter()
        .map(|k| view.observation(k).cloned().expect("an observation"))
        .collect()
}

fn op(target: &ObjectRef, field: Option<&str>, change: Change) -> Operation {
    Operation {
        target: target.clone(),
        field: field.map(Into::into),
        change,
        inverse: Change::Irreversible,
    }
}

fn change(fake: &Fake, ops: Vec<Operation>) -> ChangeSet {
    let mut keys: Vec<ObjectRef> = Vec::new();
    for op in &ops {
        if !keys.contains(op.owner()) {
            keys.push(op.owner().clone());
        }
    }
    ChangeSet {
        baselines: baselines(fake, &keys),
        operations: ops,
    }
}

fn one_unit(change: &ChangeSet) -> Unit {
    let mut units = units(change).expect("the units");
    assert_eq!(units.len(), 1, "{units:#?}");
    units.remove(0)
}

fn committed(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Committed { readback, .. } if readback.drift.is_empty())
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

fn create(name: &str) -> Operation {
    let fields = [
        ("description", text("chain format")),
        ("definition", text("set x 1")),
    ]
    .into_iter()
    .map(|(k, v)| (Box::from(k), v))
    .collect();
    op(&key(name), None, Change::Create(fields))
}

#[test]
fn the_catalogue_gives_the_item_of_the_metadata_formats() {
    let item = item(&Kind::new(KIND)).expect("the item");
    assert_eq!(item.folder, "/Common");
    assert_eq!(item.create_button, "finished");
    assert_eq!(
        item.fields.keys().map(String::as_str).collect::<Vec<_>>(),
        ["definition", "description"]
    );
    assert!(is_tmui(&Kind::new(KIND)));
    assert!(!is_tmui(&Kind::new("ltm/virtual")));
}

#[test]
fn a_form_goes_as_a_browser_sends_it() {
    let html = r#"<form name="myform">
<input type="hidden" name="handler" value="/tmui/x/properties"/>
<input type="text" name="a" value="1"/><input type="hidden" name="a_before" value="1"/>
<input type="checkbox" name="on" value="true" checked/>
<input type="checkbox" name="off" value="true"/>
<div style="display: none"><input name="hidden" value="h"/><input name="kept" value="k" submit="always"/></div>
<div style="display:none" display="advanced"><input name="advanced" value="v"/></div>
<select name="one"><option value="x">x</option><option value="y">y</option></select>
<select name="all" multiple submit="all"><option value="p">p</option><option value="q">q</option></select>
<select name="none" multiple><option value="z">z</option></select>
<input type="text" name="locked" value="l" disabled/>
<input type="submit" name="update" id="props_update" value="Update"/>
<input type="submit" name="delete" value="Delete"/>
</form>"#;
    let form = &bigip_driver_tmui::html::forms(html)[0];
    let body = fill(
        form,
        &[
            ("a".into(), "2".into()),
            ("off".into(), "true".into()),
            ("on".into(), String::new()),
        ],
        "update",
    )
    .expect("the fields");
    let pairs: Vec<(&str, &str)> = body.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    assert_eq!(
        pairs,
        [
            ("handler", "/tmui/x/properties"),
            ("a", "2"),
            ("a_before", "1"),
            ("off", "true"),
            ("kept", "k"),
            ("advanced", "v"),
            ("one", "x"),
            ("all", "p"),
            ("all", "q"),
            ("locked", "l"),
            ("update", "Update"),
        ]
    );
    assert_eq!(
        query(form, "update"),
        "__handler=%2Ftmui%2Fx%2Fproperties&__source=props_update&__linked=false&__fromError=false"
    );
    let missing = fill(form, &[("nope".into(), "1".into())], "update").unwrap_err();
    assert_eq!(missing.code, "bigip.tmui.form");
    assert_eq!(
        fill(form, &[], "finished").unwrap_err().code,
        "bigip.tmui.form"
    );
}

#[test]
fn a_load_reads_the_list_and_each_properties_page() {
    let fake = Fake::default();
    fake.0.lock().unwrap().formats.insert(
        "/Common/f1".into(),
        ("one & two".into(), "set a 1\nset b 2".into()),
    );
    let plan = ReadPlan {
        names: vec![key("/Common/gone")],
        kinds: [Kind::new(KIND)].into_iter().collect(),
        ..ReadPlan::default()
    };
    let batch = Src(codec(&fake))
        .read(&Call::new(), &plan)
        .expect("the read");
    assert_eq!(batch.inputs.len(), 1);
    let input = &batch.inputs[0].input;
    assert_eq!(input.name.as_deref(), Some("/Common/f1"));
    assert_eq!(
        input.words.get("description").map(|w| &**w),
        Some("one & two")
    );
    assert_eq!(
        input.words.get("definition").map(|w| &**w),
        Some("set a 1\nset b 2")
    );
    assert_eq!(batch.absent, [key("/Common/gone")]);
}

#[test]
fn each_object_is_one_form() {
    let fake = Fake::default();
    let set = change(&fake, vec![create("/Common/f1")]);
    let unit = one_unit(&set);
    assert_eq!(unit.route, ROUTE);
    assert_eq!(unit.family(), crate::port::Family::Tmui);
    assert_eq!(
        unit.steps,
        [Step::Form {
            page: "pem/sfc/metadata_format/create.jsp".into(),
            button: "finished".into(),
            fields: vec![
                ("name".into(), "f1".into()),
                ("definition".into(), "set x 1".into()),
                ("description".into(), "chain format".into()),
            ],
        }]
    );
    fake.0
        .lock()
        .unwrap()
        .formats
        .insert("/Common/f1".into(), ("d".into(), "s".into()));
    let set = change(
        &fake,
        vec![
            op(
                &key("/Common/f1"),
                Some("description"),
                Change::Set(text("new")),
            ),
            op(&key("/Common/f1"), Some("definition"), Change::Clear),
        ],
    );
    let unit = one_unit(&set);
    assert_eq!(
        unit.steps,
        [Step::Form {
            page: "pem/sfc/metadata_format/properties.jsp?name=/Common/f1".into(),
            button: "update".into(),
            fields: vec![
                ("description".into(), "new".into()),
                ("definition".into(), String::new()),
            ],
        }]
    );
    let set = change(&fake, vec![op(&key("/Common/f1"), None, Change::Delete)]);
    assert!(matches!(
        &one_unit(&set).steps[0],
        Step::Form { button, fields, .. } if button == "delete" && fields.is_empty()
    ));
    let outside = ChangeSet {
        baselines: vec![],
        operations: vec![create("/tenant/f2")],
    };
    assert_eq!(units(&outside).unwrap_err().code, "bigip.tmui.name");
    // Two units of the GUI never join one group.
    let two = ChangeSet {
        baselines: vec![],
        operations: vec![create("/Common/a"), create("/Common/b")],
    };
    assert_eq!(Unit::groups(units(&two).unwrap()).len(), 2);
}

#[test]
fn a_save_posts_the_whole_form_and_reads_back() {
    let fake = Fake::default();
    let set = change(&fake, vec![create("/Common/f1")]);
    let unit = one_unit(&set);
    let receipts = Receipts::default();
    let tmui = codec(&fake);
    let outcome = tmui.submit(&Call::new(), &unit, "a1", &receipts, &Src(tmui.clone()));
    assert!(committed(&outcome), "{outcome:#?}");
    let device = fake.0.lock().unwrap();
    assert_eq!(
        device.formats.get("/Common/f1"),
        Some(&("chain format".into(), "set x 1".into()))
    );
    assert_eq!(device.posts.len(), 1);
    assert!(device.posts[0].starts_with(
        "__handler=%2Ftmui%2Fpem%2Fsfc%2Fmetadata_format%2Fcreate&__source=finished&"
    ));
    assert!(device.posts[0].contains(r#"("finished", "Finished")"#));
    assert!(!device.posts[0].contains("repeat"));
    assert_eq!(receipts.0.lock().unwrap().len(), 1);
}

#[test]
fn an_object_that_changed_after_the_preview_gets_no_form() {
    let fake = Fake::default();
    let set = change(&fake, vec![create("/Common/f1")]);
    let unit = one_unit(&set);
    // Another client made it after the preview.
    fake.0
        .lock()
        .unwrap()
        .formats
        .insert("/Common/f1".into(), ("x".into(), "y".into()));
    let tmui = codec(&fake);
    let outcome = tmui.submit(
        &Call::new(),
        &unit,
        "a1",
        &Receipts::default(),
        &Src(tmui.clone()),
    );
    assert!(
        matches!(&outcome, Outcome::NotCommitted { proof: Proof::Stale, cause } if cause.code == "bigip.tmui.stale"),
        "{outcome:#?}"
    );
    assert_eq!(fake.0.lock().unwrap().posts, Vec::<String>::new());
}

#[test]
fn a_message_of_the_page_is_a_refusal() {
    let fake = Fake::default();
    let set = change(&fake, vec![create("/Common/f1")]);
    let unit = one_unit(&set);
    fake.0.lock().unwrap().refuse = Some("Invalid definition");
    let tmui = codec(&fake);
    let outcome = tmui.submit(
        &Call::new(),
        &unit,
        "a1",
        &Receipts::default(),
        &Src(tmui.clone()),
    );
    assert!(
        matches!(&outcome, Outcome::Refused { problem, .. }
            if problem.code == "bigip.tmui.refused" && problem.message.contains("Invalid definition")),
        "{outcome:#?}"
    );
}

#[test]
fn a_lost_reply_resolves_by_a_readback_after_the_request_limit() {
    for applied in [true, false] {
        let fake = Fake::default();
        let set = change(&fake, vec![create("/Common/f1")]);
        let unit = one_unit(&set);
        fake.0.lock().unwrap().drop = Some(applied);
        let tmui = codec(&fake);
        let receipts = Receipts::default();
        let outcome = tmui.submit(&Call::new(), &unit, "a1", &receipts, &Src(tmui.clone()));
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:#?}");
        assert!(receipts.0.lock().unwrap().iter().any(Receipt::sent));
        let receipt = receipts.0.lock().unwrap().last().cloned();
        let Some(Receipt::Form { at, .. }) = receipt else {
            panic!("a form receipt: {receipt:?}");
        };
        let src = Src(tmui.clone());
        // The device gives its request limit, 300 s.
        let limit = |_: &Call| Ok(300);
        let resolve = |now| {
            resolve_at(
                &Call::new(),
                &unit,
                "a1",
                receipt.as_ref(),
                &src,
                &limit,
                now,
            )
        };
        let soon = resolve(at + 10);
        let late = resolve(at + 300);
        // A limit that cannot be read proves nothing, however late.
        let unread = |_: &Call| {
            Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "lost",
            ))
        };
        let blind = resolve_at(
            &Call::new(),
            &unit,
            "a1",
            receipt.as_ref(),
            &src,
            &unread,
            at + 10_000,
        );
        if !applied {
            assert!(
                matches!(&blind, Outcome::InDoubt { cause, .. }
                    if cause.code == "bigip.tmui.pending" && cause.message.contains("could not be read")),
                "{blind:#?}"
            );
        }
        if applied {
            assert!(committed(&soon), "{soon:#?}");
            assert!(committed(&late), "{late:#?}");
        } else {
            // The device can still run the save until the limit has passed.
            assert!(
                matches!(&soon, Outcome::InDoubt { cause, next_check, .. }
                    if cause.code == "bigip.tmui.pending"
                        && *next_check > std::time::SystemTime::now() + std::time::Duration::from_secs(280)),
                "{soon:#?}"
            );
            assert!(
                matches!(&late, Outcome::NotCommitted { proof: Proof::Revoked, cause } if cause.code == "bigip.tmui.lost"),
                "{late:#?}"
            );
        }
        assert_eq!(fake.0.lock().unwrap().posts.len(), 1, "one post only");
    }
}

#[test]
fn a_profile_without_a_gui_driver_refuses_an_item_of_the_gui() {
    let set = ChangeSet {
        baselines: vec![],
        operations: vec![create("/Common/f1")],
    };
    let rest = crate::codec::rest::RestCodec::new(Fake::default());
    let problem = crate::port::Transactions::units(&rest, &set).unwrap_err();
    assert_eq!(
        (problem.class, problem.code.as_str()),
        (Class::Unsupported, "bigip.tmui.driver")
    );
    let with =
        crate::codec::rest::RestCodec::new(Fake::default()).with_tmui(codec(&Fake::default()));
    let units = crate::port::Transactions::units(&with, &set).expect("the units");
    assert!(crate::port::Transactions::owns(&with, &units[0]));
}

#[test]
fn a_lost_create_does_not_claim_an_object_of_another_writer() {
    for (definition, equal) in [("set x 1", true), ("set x 2", false)] {
        let fake = Fake::default();
        let unit = one_unit(&change(&fake, vec![create("/Common/f1")]));
        fake.0.lock().unwrap().drop = Some(false);
        let tmui = codec(&fake);
        let src = Src(tmui.clone());
        let receipts = Receipts::default();
        let sent = tmui.submit(&Call::new(), &unit, "a1", &receipts, &src);
        assert!(matches!(sent, Outcome::InDoubt { .. }), "{sent:#?}");
        let other = ("chain format".to_owned(), definition.to_owned());
        fake.0
            .lock()
            .unwrap()
            .formats
            .insert("/Common/f1".into(), other);
        let receipt = receipts.0.lock().unwrap().last().cloned();
        let limit = |_: &Call| Ok(300);
        for now in [unix_now(), unix_now() + 600] {
            let settled = resolve_at(
                &Call::new(),
                &unit,
                "a1",
                receipt.as_ref(),
                &src,
                &limit,
                now,
            );
            if equal {
                // An equal object is evidence by readback only.
                assert!(committed(&settled), "{settled:#?}");
            } else {
                assert!(
                    matches!(&settled, Outcome::InDoubt { cause, .. }
                        if cause.message.contains("/Common/f1.definition")),
                    "{settled:#?}"
                );
            }
        }
    }
}
