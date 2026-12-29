// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The `ZoneRunner` codec against a simulated name server: the configuration
//! file, the records of each zone and view, the daemon, and a connection
//! that drops after a command.

use std::sync::Mutex;

use bigip_call::{Call, Class, Delivery, Problem, RetryClass};
use bigip_object::{ObjectRef, Observation, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::ShellReply;

use super::*;
use crate::port::{ChangeSet, Outcome, Proof, Receipt, Recorder};

const CONF_TEXT: &str = r#"#restrict rndc access to local machines
controls {
    inet 127.0.0.1 port 953 allow {
        127.0.0.1;
    };
};

options {
    listen-on port 53 {
        127.0.0.1;
        "zrd-acl-000-000";
    };
    recursion no;
    directory "/config/namedb";
    allow-transfer {
        localhost;
    };
    check-integrity yes;
    max-journal-size 1M;
    version "none";
};

acl "zrd-acl-000-000" {
    127.10.0.0;
};

view "external" {
    match-clients {
        "zrd-acl-000-000";
        any;
    };
    zone "zz-test.example." {
        type master;
        file "db.external.zz-test.example.";
        allow-update {
            localhost;
        };
    };
};
"#;

/// One record: owner, TTL, type and data.
type Record = (String, i64, String, String);

#[derive(Default)]
struct Device {
    conf: String,
    zones: BTreeMap<(String, String), Vec<Record>>,
    files: BTreeMap<String, String>,
    zrd: bool,
    /// A command prefix whose connection drops, and whether the command
    /// applied before the drop.
    drop: Option<(&'static str, bool)>,
    log: Vec<String>,
    /// The check of the name server refuses each configuration.
    refuses: bool,
}

struct Fake(Mutex<Device>);

fn rec(owner: &str, ttl: i64, kind: &str, data: &str) -> Record {
    (owner.into(), ttl, kind.into(), data.into())
}

fn device() -> Fake {
    let zone = "zz-test.example.";
    let mut zones = BTreeMap::new();
    zones.insert(
        ("external".into(), zone.into()),
        vec![
            rec(
                zone,
                300,
                "SOA",
                "ns1.zz-test.example. hostmaster.zz-test.example. 7 3600 600 86400 300",
            ),
            rec(zone, 300, "NS", "ns1.zz-test.example."),
            rec("ns1.zz-test.example.", 300, "A", "192.0.2.53"),
            rec("www.zz-test.example.", 300, "A", "192.0.2.10"),
        ],
    );
    Fake(Mutex::new(Device {
        conf: CONF_TEXT.into(),
        zones,
        zrd: true,
        ..Device::default()
    }))
}

fn reply(stdout: &str, exit: i32) -> ShellReply {
    ShellReply {
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
        exit: Some(exit),
    }
}

fn between<'t>(text: &'t str, start: &str, end: &str) -> Option<&'t str> {
    let at = text.find(start)? + start.len();
    let rest = &text[at..];
    Some(&rest[..rest.find(end)?])
}

impl Device {
    fn conf(&self) -> Conf {
        Conf::read(&self.conf).expect("the simulated file parses")
    }

    /// The view whose address is `address`.
    fn view_at(&self, address: &str) -> Option<String> {
        self.conf()
            .views()
            .into_iter()
            .find(|v| v.address.as_deref() == Some(address))
            .map(|v| v.name)
    }

    fn transfer(&self, script: &str) -> String {
        let mut out = String::new();
        for part in script.split("echo '@@@ ").skip(1) {
            let (head, rest) = part.split_once('\'').unwrap_or_default();
            let (view, zone) = head.split_once(' ').unwrap_or_default();
            let _ = writeln!(out, "@@@ {view} {zone}");
            let address = between(rest, "-b ", " ").unwrap_or_default();
            let records = self.zones.get(&(view.to_owned(), zone.to_owned()));
            match (self.view_at(address).as_deref() == Some(view), records) {
                (true, Some(records)) => {
                    for (owner, ttl, kind, data) in records {
                        let _ = writeln!(out, "{owner}\t{ttl}\tIN\t{kind}\t{data}");
                    }
                }
                _ => out.push_str("; Transfer failed.\n"),
            }
        }
        out
    }

    /// Applies a dynamic update, as the name server does: all or nothing.
    fn update(&mut self, script: &str) -> ShellReply {
        let address = between(script, "local ", "\n").unwrap_or_default();
        let zone = between(script, "zone ", "\n")
            .unwrap_or_default()
            .to_owned();
        let Some(view) = self.view_at(address) else {
            return ShellReply {
                stdout: vec![],
                stderr: b"update failed: NOTAUTH".to_vec(),
                exit: Some(2),
            };
        };
        let Some(records) = self.zones.get(&(view.clone(), zone.clone())) else {
            return ShellReply {
                stdout: vec![],
                stderr: b"update failed: NOTAUTH".to_vec(),
                exit: Some(2),
            };
        };
        let mut next = records.clone();
        let mut wanted: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for line in script.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.as_slice() {
                ["prereq", "nxrrset", owner, "IN", kind] => {
                    if next.iter().any(|r| r.0 == *owner && r.2 == *kind) {
                        return fail("YXRRSET");
                    }
                }
                ["prereq", "yxrrset", owner, "IN", kind, data @ ..] => {
                    wanted
                        .entry(((*owner).into(), (*kind).into()))
                        .or_default()
                        .push(data.join(" "));
                }
                ["update", "delete", owner, "IN", kind] => {
                    for ((o, k), want) in std::mem::take(&mut wanted) {
                        let mut have: Vec<String> = next
                            .iter()
                            .filter(|r| r.0 == o && r.2 == k)
                            .map(|r| r.3.clone())
                            .collect();
                        let mut want = want;
                        have.sort();
                        want.sort();
                        if have != want {
                            return fail("NXRRSET");
                        }
                    }
                    next.retain(|r| !(r.0 == *owner && r.2 == *kind));
                }
                ["update", "add", owner, ttl, "IN", kind, data @ ..] => {
                    next.push(rec(owner, ttl.parse().unwrap_or(0), kind, &data.join(" ")));
                }
                _ => {}
            }
        }
        self.zones.insert((view, zone), next);
        reply("", 0)
    }

    /// The name server reads the file again: a new zone loads its file.
    fn reconfig(&mut self) {
        let conf = self.conf();
        let mut zones = BTreeMap::new();
        for view in conf.views() {
            for zone in view.zones {
                let key = (view.name.clone(), zone.name.clone());
                let records = self.zones.remove(&key).unwrap_or_else(|| {
                    let path = format!("{ZONES}/{}", zone.file.clone().unwrap_or_default());
                    self.files.get(&path).map_or_else(Vec::new, |text| {
                        text.lines()
                            .filter(|l| !l.starts_with('$'))
                            .filter_map(|l| {
                                let w: Vec<&str> = l.split_whitespace().collect();
                                let [owner, "IN", kind, data @ ..] = w.as_slice() else {
                                    return None;
                                };
                                Some(rec(owner, 300, kind, &data.join(" ")))
                            })
                            .collect()
                    })
                });
                zones.insert(key, records);
            }
        }
        self.zones = zones;
    }

    fn run(&mut self, command: &str, input: Option<&str>) -> ShellReply {
        if command.starts_with("if [ -e /var/named/config/named.conf ]") {
            return reply(&format!("{}\n{}", digest(&self.conf), self.conf), 0);
        }
        if command.contains(" axfr; ") {
            return reply(&self.transfer(command), 0);
        }
        match command {
            "bigstart stop zrd" => {
                self.zrd = false;
                return reply("", 0);
            }
            "bigstart start zrd" => {
                // The daemon writes the file again in its own layout: the
                // mark of the attempt goes.
                if !self.zrd {
                    self.conf = render(&self.conf().stmts);
                }
                self.zrd = true;
                return reply("", 0);
            }
            "rndc reconfig" => {
                self.reconfig();
                return reply("", 0);
            }
            _ => {}
        }
        if command.starts_with("grep -qF ") {
            let name = between(command, "grep -qF '", "'").unwrap_or_default();
            let path = between(command, "test ! -e '", "'").unwrap_or_default();
            if self.conf.contains(name) {
                return reply("", 0);
            }
            let digest = self.files.get(path).map(|text| digest(text));
            if digest.is_some() && digest.as_deref() == between(command, " = ", " ]") {
                self.files.remove(path);
            }
            let left = self.files.contains_key(path);
            return reply(if left { "__bigip_left__\n" } else { "" }, 0);
        }
        if let Some(path) = between(command, "cat > '", "'") {
            let before = self
                .files
                .insert(path.into(), input.unwrap_or_default().into());
            if command.starts_with("test ! -e ") {
                return reply(before.map_or("", |_| "__bigip_there__\n"), 0);
            }
            if command.contains("named-checkconf")
                && (self.refuses || Conf::read(input.unwrap_or_default()).is_err())
            {
                self.files.remove(path);
                return reply("", 1);
            }
            return reply("", 0);
        }
        if command.starts_with("[ \"$(sha256sum") {
            let wanted = between(command, " = ", " ]").unwrap_or_default();
            let staged = between(command, "mv '", "'").unwrap_or_default().to_owned();
            if digest(&self.conf) == wanted
                && let Some(text) = self.files.remove(&staged)
            {
                self.conf = text;
                return reply("", 0);
            }
            self.files.remove(&staged);
            return reply("__bigip_stale__\n", 3);
        }
        if command.starts_with("f=/var/tmp/bigip-zonerunner-") {
            return self.update(input.unwrap_or_default());
        }
        if command.starts_with("test -e ") {
            let path = between(command, "test -e '", "'").unwrap_or_default();
            let mut out = String::new();
            if self.files.contains_key(path) {
                out.push_str("__bigip_pending__\n");
            }
            out.push_str(self.conf.lines().next().unwrap_or_default());
            out.push('\n');
            out.push_str(if self.zrd {
                "zrd run (pid 1) 1 hours\n"
            } else {
                "zrd down\n"
            });
            return reply(&out, 0);
        }
        if let Some(rest) = command.strip_prefix("rm -f ") {
            for path in rest.split_whitespace().map(|p| p.trim_matches(['\'', ';'])) {
                self.files.remove(path);
            }
            return reply("", 0);
        }
        reply("", 127)
    }
}

fn fail(code: &str) -> ShellReply {
    ShellReply {
        stdout: vec![],
        stderr: format!("update failed: {code}").into_bytes(),
        exit: Some(2),
    }
}

impl Shell for Fake {
    fn sh(
        &self,
        _call: &Call,
        command: &str,
        input: Option<&str>,
        _class: RetryClass,
    ) -> Result<ShellReply, Problem> {
        let mut device = self.0.lock().expect("the device lock");
        device.log.push(command.to_owned());
        if let Some((prefix, applied)) = device.drop
            && command.starts_with(prefix)
        {
            device.drop = None;
            if applied {
                let _ = device.run(command, input);
            }
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.test.drop",
                "the connection dropped",
            )
            .delivered(Delivery::MaybeDelivered));
        }
        Ok(device.run(command, input))
    }
}

/// The source of the readback: the codec over the simulated shell.
struct Src<'f>(&'f Fake);

impl crate::Source for Src<'_> {
    fn identity(&self, _call: &Call) -> Result<crate::DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.test.identity",
            "none",
        ))
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = empty();
        ZoneRunner::new(self.0).read_into(call, plan, &mut batch)?;
        Ok(batch)
    }
}

fn empty() -> Batch {
    Batch {
        inputs: vec![],
        absent: vec![],
        epochs: BTreeMap::new(),
        source: "zonerunner".into(),
        complete: true,
        supplied: true,
        reach: crate::Reach::Kinds,
        activations: BTreeMap::new(),
        joined: crate::Joined::default(),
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

fn record(owner: &str, kind: &str) -> ObjectRef {
    record_ref("external", "zz-test.example.", owner, kind)
}

/// The observations of these keys, as a load gives them.
fn baselines(fake: &Fake, keys: &[ObjectRef]) -> Vec<Observation> {
    let view = crate::read_codec(
        &Call::new(),
        "lab",
        &Src(fake),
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

fn fields(pairs: &[(&str, Value)]) -> BTreeMap<Box<str>, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).into(), v.clone()))
        .collect()
}

fn text_value(text: &str) -> Value {
    Value::Text(text.into())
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

#[test]
fn the_file_parses_and_renders_with_views_zones_and_addresses() {
    let conf = Conf::read(CONF_TEXT).expect("parses");
    let views = conf.views();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].name, "external");
    assert_eq!(views[0].address.as_deref(), Some("127.10.0.0"));
    assert_eq!(views[0].clients, vec!["any".to_owned()]);
    assert_eq!(views[0].zones[0].name, "zz-test.example.");
    assert_eq!(
        views[0].zones[0].allow_update.as_deref(),
        Some(&["localhost".to_owned()][..])
    );
    // The rendered file parses to the same statements.
    let again = Conf::read(&render(&conf.stmts)).expect("parses again");
    assert_eq!(again.stmts, conf.stmts);
}

#[test]
fn a_load_gives_options_views_zones_and_record_sets_without_the_soa() {
    let fake = device();
    let read = |kind: &str| {
        crate::read_codec(&Call::new(), "lab", &Src(&fake), &crate::Read::kind(kind))
            .expect("the read")
    };
    let view = read("zonerunner/record");
    let www = view
        .observation(&record("www.zz-test.example.", "A"))
        .expect("www");
    assert_eq!(www.field("data").value(), Some(&text_value("192.0.2.10")));
    assert_eq!(www.field("ttl").value(), Some(&Value::Integer(300)));
    assert!(
        view.observation(&record("zz-test.example.", "SOA"))
            .is_none()
    );
    let view = read("zonerunner/zone");
    let zone = view
        .observation(&zone_ref("external", "zz-test.example."))
        .expect("the zone");
    assert_eq!(
        zone.field("soa").value(),
        Some(&text_value(
            "ns1.zz-test.example. hostmaster.zz-test.example. 3600 600 86400 300"
        ))
    );
    assert_eq!(
        zone.field("name-servers").value(),
        Some(&text_value("ns1.zz-test.example."))
    );
    let view = read("zonerunner/view");
    let external = view.observation(&view_ref("external")).expect("the view");
    assert_eq!(
        external.field("match-clients").value(),
        Some(&text_value("any"))
    );
    let view = read("zonerunner/options");
    let options = view.observation(&options_ref()).expect("the options");
    assert_eq!(
        options.field("recursion").value(),
        Some(&Value::Flag(false))
    );
    assert_eq!(
        options.field("max-journal-size").value(),
        Some(&text_value("1M"))
    );
    // `none` reads as no value, as in tmsh: the name server hides its
    // version.
    assert_eq!(options.field("version").value(), None);
}

#[test]
fn a_record_change_is_one_dynamic_update_with_prerequisites() {
    let fake = device();
    let www = record("www.zz-test.example.", "A");
    let mail = record("mail.zz-test.example.", "A");
    let set = change(
        &fake,
        vec![
            op(
                &www,
                Some("data"),
                Change::Set(text_value("192.0.2.10\n192.0.2.11")),
            ),
            op(
                &mail,
                None,
                Change::Create(fields(&[
                    ("ttl", Value::Integer(60)),
                    ("data", text_value("192.0.2.25")),
                ])),
            ),
        ],
    );
    let unit = one_unit(&set);
    assert_eq!(unit.route, UPDATE_ROUTE);
    assert_eq!(unit.joined.len(), 1);
    let Some(Step::Shell {
        input: Some(body), ..
    }) = unit.steps.first()
    else {
        panic!("no update: {unit:#?}");
    };
    assert!(
        body.contains("prereq yxrrset www.zz-test.example. IN A 192.0.2.10\n"),
        "{body}"
    );
    assert!(
        body.contains("prereq nxrrset mail.zz-test.example. IN A\n"),
        "{body}"
    );
    assert!(
        body.contains("update add www.zz-test.example. 300 IN A 192.0.2.11\n"),
        "{body}"
    );
    assert!(
        body.contains("update add mail.zz-test.example. 60 IN A 192.0.2.25\n"),
        "{body}"
    );
    let receipts = Receipts::default();
    let outcome = ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &receipts, &Src(&fake));
    assert!(committed(&outcome), "{outcome:#?}");
    // The update goes from the address of the view.
    let log = fake.0.lock().expect("lock").log.join("\n");
    assert!(log.contains("f=/var/tmp/bigip-zonerunner-"), "{log}");
}

#[test]
fn a_set_that_changed_after_the_preview_fails_its_prerequisite_and_changes_nothing() {
    let fake = device();
    let www = record("www.zz-test.example.", "A");
    let set = change(
        &fake,
        vec![op(
            &www,
            Some("data"),
            Change::Set(text_value("192.0.2.99")),
        )],
    );
    let unit = one_unit(&set);
    // Another writer changes the set.
    fake.0
        .lock()
        .expect("lock")
        .zones
        .get_mut(&("external".into(), "zz-test.example.".into()))
        .expect("the zone")
        .iter_mut()
        .find(|r| r.0 == "www.zz-test.example.")
        .expect("www")
        .3 = "192.0.2.77".into();
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(
        matches!(&outcome, Outcome::NotCommitted { proof: Proof::Stale, cause } if cause.code == "bigip.zonerunner.prerequisite"),
        "{outcome:#?}"
    );
}

#[test]
fn a_dropped_update_resolves_by_a_read_of_each_set() {
    // The update applied, then the connection dropped.
    let fake = device();
    let www = record("www.zz-test.example.", "A");
    let set = change(
        &fake,
        vec![op(&www, Some("ttl"), Change::Set(Value::Integer(120)))],
    );
    let unit = one_unit(&set);
    fake.0.lock().expect("lock").drop = Some(("f=/var/tmp/bigip-zonerunner-", true));
    let receipts = Receipts::default();
    let outcome = ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &receipts, &Src(&fake));
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:#?}");
    assert!(receipts.0.lock().expect("lock").iter().any(Receipt::sent));
    let resolved = ZoneRunner::new(&fake).resolve(&Call::new(), &unit, "a1", &Src(&fake));
    assert!(committed(&resolved), "{resolved:#?}");

    // The connection dropped before the update applied: nothing of it is
    // left to go, so it did not commit.
    let fake = device();
    let set = change(
        &fake,
        vec![op(&www, Some("ttl"), Change::Set(Value::Integer(120)))],
    );
    let unit = one_unit(&set);
    fake.0.lock().expect("lock").drop = Some(("f=/var/tmp/bigip-zonerunner-", false));
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:#?}");
    ZoneRunner::new(&fake)
        .revoke(&Call::new(), &unit)
        .expect("the revoke");
    let resolved = ZoneRunner::new(&fake).resolve(&Call::new(), &unit, "a1", &Src(&fake));
    assert!(
        matches!(
            resolved,
            Outcome::NotCommitted {
                proof: Proof::Revoked,
                ..
            }
        ),
        "{resolved:#?}"
    );
}

fn new_view_and_zone(fake: &Fake) -> ChangeSet {
    let view = view_ref("inside");
    let zone = zone_ref("inside", "in.example.");
    change(
        fake,
        vec![
            op(
                &view,
                None,
                Change::Create(fields(&[("match-clients", text_value("10.0.0.0/8"))])),
            ),
            op(
                &zone,
                None,
                Change::Create(fields(&[
                    (
                        "soa",
                        text_value("ns1.in.example. hostmaster.in.example. 3600 600 86400 300"),
                    ),
                    ("name-servers", text_value("ns1.in.example.")),
                ])),
            ),
            op(
                &options_ref(),
                Some("version"),
                Change::Set(text_value("hidden")),
            ),
        ],
    )
}

#[test]
fn views_zones_and_options_go_in_one_edit_of_the_file_with_the_daemon_stopped() {
    let fake = device();
    let set = new_view_and_zone(&fake);
    let unit = one_unit(&set);
    assert_eq!(unit.route, CONFIG_ROUTE);
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(committed(&outcome), "{outcome:#?}");
    let device = fake.0.lock().expect("lock");
    assert!(device.zrd);
    let conf = device.conf();
    let inside = conf.view("inside").expect("the new view");
    assert_eq!(inside.address.as_deref(), Some("127.10.0.1"));
    assert_eq!(inside.clients, vec!["10.0.0.0/8".to_owned()]);
    // The new view goes before the view that matches any client.
    assert_eq!(conf.views()[0].name, "inside");
    assert!(
        device
            .files
            .contains_key(&format!("{ZONES}/db.inside.in.example."))
    );
    assert!(
        device.conf.contains("version \"hidden\";"),
        "{}",
        device.conf
    );
    let order: Vec<&str> = device
        .log
        .iter()
        .map(String::as_str)
        .filter(|c| c.starts_with("bigstart") || c.starts_with("rndc") || c.starts_with("[ "))
        .collect();
    assert_eq!(order[0], "bigstart stop zrd");
    assert!(order[1].starts_with("[ "));
    assert_eq!(&order[2..], ["rndc reconfig", "bigstart start zrd"]);
}

#[test]
fn a_refused_zone_takes_only_its_own_new_file_away() {
    let path = format!("{ZONES}/db.inside.in.example.");
    for there in [false, true] {
        let fake = device();
        let set = new_view_and_zone(&fake);
        let unit = one_unit(&set);
        {
            let mut device = fake.0.lock().expect("lock");
            device.refuses = true;
            if there {
                device.files.insert(path.clone(), "of another".into());
            }
        }
        let runner = ZoneRunner::new(&fake);
        let outcome = runner.submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
        let Outcome::Refused { problem, .. } = &outcome else {
            panic!("{outcome:#?}");
        };
        assert_eq!(problem.code, "bigip.zonerunner.config");
        assert_eq!(
            problem.message.contains(&path),
            there,
            "{}",
            problem.message
        );
        let device = fake.0.lock().expect("lock");
        assert_eq!(device.files.contains_key(&path), there);
        assert!(device.zrd);
        assert!(!device.conf.contains("in.example."));
    }
}

#[test]
fn an_edit_whose_objects_changed_after_the_preview_changes_nothing() {
    let fake = device();
    let set = new_view_and_zone(&fake);
    let unit = one_unit(&set);
    // Another writer sets the version.
    {
        let mut device = fake.0.lock().expect("lock");
        device.conf = device
            .conf
            .replace("version \"none\";", "version \"other\";");
    }
    let before = fake.0.lock().expect("lock").conf.clone();
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(
        matches!(
            outcome,
            Outcome::NotCommitted {
                proof: Proof::Stale,
                ..
            }
        ),
        "{outcome:#?}"
    );
    let device = fake.0.lock().expect("lock");
    // The daemon starts again, and writes the same file in its own layout.
    assert_eq!(
        device.conf().stmts,
        Conf::read(&before).expect("parses").stmts
    );
    assert!(device.zrd, "the daemon starts again");
}

#[test]
fn a_dropped_edit_resolves_by_the_file_and_the_daemon() {
    // The file was replaced, then the connection dropped: the daemon is
    // still stopped. The resolve starts it, and reads back.
    let fake = device();
    let set = new_view_and_zone(&fake);
    let unit = one_unit(&set);
    fake.0.lock().expect("lock").drop = Some(("[ \"$(sha256sum", true));
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:#?}");
    assert!(!fake.0.lock().expect("lock").zrd);
    let resolved = ZoneRunner::new(&fake).resolve(&Call::new(), &unit, "a1", &Src(&fake));
    assert!(committed(&resolved), "{resolved:#?}");
    assert!(fake.0.lock().expect("lock").zrd);

    // The connection dropped before the replacement: the staged file is
    // still there, so the attempt is in doubt until a revoke removes it.
    let fake = device();
    let set = new_view_and_zone(&fake);
    let unit = one_unit(&set);
    fake.0.lock().expect("lock").drop = Some(("[ \"$(sha256sum", false));
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a1", &Receipts::default(), &Src(&fake));
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:#?}");
    let resolved = ZoneRunner::new(&fake).resolve(&Call::new(), &unit, "a1", &Src(&fake));
    assert!(matches!(resolved, Outcome::InDoubt { .. }), "{resolved:#?}");
    ZoneRunner::new(&fake)
        .revoke(&Call::new(), &unit)
        .expect("the revoke");
    let resolved = ZoneRunner::new(&fake).resolve(&Call::new(), &unit, "a1", &Src(&fake));
    assert!(
        matches!(
            resolved,
            Outcome::NotCommitted {
                proof: Proof::Revoked,
                ..
            }
        ),
        "{resolved:#?}"
    );
    assert!(fake.0.lock().expect("lock").zrd);
}

#[test]
fn a_zone_and_its_records_go_as_the_edit_then_the_update() {
    let fake = device();
    let zone = zone_ref("external", "new.example.");
    let www = record_ref("external", "new.example.", "www.new.example.", "A");
    let set = change(
        &fake,
        vec![
            op(
                &zone,
                None,
                Change::Create(fields(&[
                    (
                        "soa",
                        text_value("ns1.new.example. hostmaster.new.example. 3600 600 86400 300"),
                    ),
                    ("name-servers", text_value("ns1.new.example.")),
                ])),
            ),
            op(
                &www,
                None,
                Change::Create(fields(&[
                    ("ttl", Value::Integer(300)),
                    ("data", text_value("192.0.2.80")),
                ])),
            ),
        ],
    );
    let units = units(&set).expect("the units");
    assert_eq!(
        units.iter().map(|u| u.route.as_str()).collect::<Vec<_>>(),
        [CONFIG_ROUTE, UPDATE_ROUTE]
    );
    for unit in &units {
        let outcome = ZoneRunner::new(&fake).submit(
            &Call::new(),
            unit,
            "a1",
            &Receipts::default(),
            &Src(&fake),
        );
        assert!(committed(&outcome), "{outcome:#?}");
    }
    // A delete of the zone takes its records with it, in the edit.
    let set = change(
        &fake,
        vec![
            op(&zone, None, Change::Delete),
            op(&www, None, Change::Delete),
        ],
    );
    let unit = one_unit(&set);
    assert_eq!(unit.route, CONFIG_ROUTE);
    let outcome =
        ZoneRunner::new(&fake).submit(&Call::new(), &unit, "a2", &Receipts::default(), &Src(&fake));
    assert!(committed(&outcome), "{outcome:#?}");
    assert!(
        !fake
            .0
            .lock()
            .expect("lock")
            .files
            .contains_key(&format!("{ZONES}/db.external.new.example."))
    );
}

#[test]
fn the_rest_codec_refuses_zonerunner() {
    let set = ChangeSet {
        baselines: vec![],
        operations: vec![op(
            &options_ref(),
            Some("version"),
            Change::Set(text_value("x")),
        )],
    };
    let codec = crate::codec::rest::RestCodec::new(crate::preview::NoExchange);
    let error = crate::port::Transactions::units(&codec, &set).expect_err("refused");
    assert_eq!(error.code, "bigip.zonerunner.driver");
}

#[test]
fn a_zone_that_the_name_server_did_not_load_reads_without_records() {
    let fake = device();
    fake.0.lock().expect("lock").zones.clear();
    let www = record("www.zz-test.example.", "A");
    let zone = zone_ref("external", "zz-test.example.");
    let view = crate::read_codec(
        &Call::new(),
        "lab",
        &Src(&fake),
        &crate::Read::keys([www.clone(), zone.clone()]),
    )
    .expect("the read");
    let zone = view.observation(&zone).expect("the zone");
    assert_eq!(zone.presence, bigip_object::Presence::Present);
    assert_eq!(zone.field("soa").value(), None);
    // The set is unknown, not absent.
    assert!(
        view.observation(&www)
            .is_none_or(|o| matches!(o.presence, bigip_object::Presence::Unknown(_))),
        "{:?}",
        view.observation(&www)
    );
}

/// Our create is lost before it applies, and another writer sends `theirs`.
fn lost_then_theirs(
    command: &'static str,
    ours: Vec<Operation>,
    theirs: Vec<Operation>,
) -> Outcome {
    let fake = device();
    let unit = one_unit(&change(&fake, ours));
    let other = one_unit(&change(&fake, theirs));
    let runner = ZoneRunner::new(&fake);
    let (call, src) = (Call::new(), Src(&fake));
    fake.0.lock().expect("lock").drop = Some((command, false));
    let sent = runner.submit(&call, &unit, "a1", &Receipts::default(), &src);
    assert!(matches!(sent, Outcome::InDoubt { .. }), "{sent:#?}");
    runner.revoke(&call, &unit).expect("the revoke");
    let sent = runner.submit(&call, &other, "b1", &Receipts::default(), &src);
    assert!(committed(&sent), "{sent:#?}");
    runner.resolve(&call, &unit, "a1", &src)
}

#[test]
fn a_lost_create_does_not_claim_an_object_of_another_writer() {
    let set = |data: &str| {
        let fields = fields(&[("ttl", Value::Integer(300)), ("data", text_value(data))]);
        let key = record("new.zz-test.example.", "A");
        vec![op(&key, None, Change::Create(fields))]
    };
    let view = |clients: &str| {
        let fields = fields(&[("match-clients", text_value(clients))]);
        vec![op(&view_ref("inside"), None, Change::Create(fields))]
    };
    let update = "f=/var/tmp/bigip-zonerunner-";
    let edit = "[ \"$(sha256sum";
    for (command, ours, theirs, field) in [
        (update, set("192.0.2.80"), set("192.0.2.81"), "A.data"),
        (
            edit,
            view("10.0.0.0/8"),
            view("10.1.0.0/16"),
            "inside.match-clients",
        ),
    ] {
        let equal = lost_then_theirs(command, ours.clone(), ours.clone());
        assert!(committed(&equal), "{equal:#?}");
        let settled = lost_then_theirs(command, ours, theirs);
        assert!(
            matches!(&settled, Outcome::InDoubt { cause, .. } if cause.message.contains(field)),
            "{settled:#?}"
        );
    }
}

/// The shell of the device, as a carrier.
struct Login(std::sync::Arc<Fake>);

impl ShellCarrier for Login {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let command = &request.command;
        let inner = command
            .strip_prefix("{ ")
            .and_then(|text| text.strip_suffix("; }"));
        let input = request.input.as_deref().map(String::from_utf8_lossy);
        let command = inner.filter(|_| input.is_some()).unwrap_or(command);
        self.0.sh(call, command, input.as_deref(), RetryClass::Once)
    }
}

struct NoTmsh;

impl bigip_transport::TmshCarrier for NoTmsh {
    fn run(
        &self,
        _: &Call,
        request: &bigip_transport::TmshRequest,
    ) -> Result<bigip_transport::TmshReply, Problem> {
        assert_eq!(
            request.command.as_deref(),
            Some("list /cm device recursive self-device base-mac"),
            "tmsh has nothing of ZoneRunner"
        );
        Ok(bigip_transport::TmshReply {
            exit: Some(0),
            stdout:
                "cm device /Common/one {\n    base-mac 00:00:5e:00:53:01\n    self-device true\n}\n"
                    .into(),
            ..bigip_transport::TmshReply::default()
        })
    }
}

/// iControl REST that answers each path with one failure.
#[derive(Clone)]
struct Failing(u16, &'static str, std::sync::Arc<Mutex<Vec<String>>>);

impl bigip_transport::HttpExchange for Failing {
    fn exchange(
        &self,
        _: &Call,
        request: &bigip_transport::HttpRequest,
    ) -> Result<bigip_transport::HttpReply, Problem> {
        self.2.lock().expect("lock").push(request.path.clone());
        Ok(bigip_transport::HttpReply {
            status: self.0,
            headers: vec![],
            body: serde_json::json!({"code": self.0, "message": self.1})
                .to_string()
                .into_bytes(),
        })
    }
}

const UNREGISTERED: &str = "Public URI path not registered";

fn rest(status: u16, text: &'static str) -> (Failing, crate::codec::rest::RestCodec<Failing>) {
    let exchange = Failing(status, text, std::sync::Arc::default());
    (
        exchange.clone(),
        crate::codec::rest::RestCodec::new(exchange),
    )
}

fn driver<S: crate::Source + crate::port::Transactions + 'static>(
    name: &str,
    codec: S,
) -> crate::ordered::Driver {
    let codec = std::sync::Arc::new(codec);
    crate::ordered::Driver {
        name: name.into(),
        source: codec.clone(),
        transactions: codec,
    }
}

/// REST first, then tmsh, on the device of `fake`.
fn both(fake: &std::sync::Arc<Fake>) -> (Failing, crate::ordered::Ordered) {
    let (exchange, rest) = rest(404, UNREGISTERED);
    let tmsh = crate::codec::tmsh::TmshCodec::new(NoTmsh)
        .with_shell(std::sync::Arc::new(Login(fake.clone())));
    let drivers = vec![driver("rest", rest), driver("tmsh", tmsh)];
    (exchange, crate::ordered::Ordered::new(drivers).unwrap())
}

fn load(source: &dyn crate::Source, read: &crate::Read) -> Result<bigip_object::View, Problem> {
    crate::read_codec(&Call::new(), "lab", source, read)
}

#[test]
fn with_rest_first_the_tmsh_driver_answers_for_zonerunner() {
    let fake = std::sync::Arc::new(device());
    let (exchange, ordered) = both(&fake);
    let zone = |view| zone_ref(view, "zz-test.example.");
    let here = [
        options_ref(),
        view_ref("external"),
        zone("external"),
        record("www.zz-test.example.", "A"),
    ];
    let gone = [
        view_ref("other"),
        zone("other"),
        record("no.zz-test.example.", "A"),
    ];
    let keys = here.iter().chain(&gone).cloned();
    let view = load(&ordered, &crate::Read::keys(keys)).unwrap();
    for (keys, presence) in [
        (&here[..], Presence::Present),
        (&gone[..], Presence::Absent),
    ] {
        for key in keys {
            let seen = view.observation(key).expect("an observation");
            assert_eq!(seen.presence, presence, "{key}");
            assert_eq!(&*seen.provenance.source, "tmsh", "{key}");
        }
    }
    let alone = load(&Src(&fake), &crate::Read::keys(here.clone())).unwrap();
    for key in &here {
        let fields = |view: &bigip_object::View| view.observation(key).unwrap().fields.clone();
        assert_eq!(fields(&view), fields(&alone), "{key}");
    }
    for key in &here {
        let kind = key.kind.path();
        let list = load(&ordered, &crate::Read::kind(&kind)).unwrap();
        assert!(list.observation(key).is_some(), "{kind}");
    }
    let family = load(&ordered, &crate::Read::kind("zonerunner/record"));
    assert_eq!(family.unwrap().observations().len(), 3);
    // The list asks REST only one time, to prove that both reach one device.
    let hardware = "/mgmt/tm/cm/device?$select=selfDevice,baseMac";
    assert_eq!(*exchange.2.lock().unwrap(), [hardware]);
}

#[test]
fn with_rest_first_zonerunner_objects_are_kept_changed_and_deleted() {
    let fake = std::sync::Arc::new(device());
    let (_, ordered) = both(&fake);
    let www = record("www.zz-test.example.", "A");
    let external = view_ref("external");
    let set = |key: &ObjectRef, field: &str, value: Value| bigip_planner::Edit::Set {
        key: key.clone(),
        path: bigip_planner::FieldPath::new([field]),
        value,
    };
    let planned = |edits: &[bigip_planner::Edit]| {
        let keys = edits.iter().map(|edit| edit.key().clone());
        let view = load(&ordered, &crate::Read::keys(keys)).unwrap();
        let preview = crate::appliance::preview(view.observations(), edits, Some(&ordered));
        assert_eq!(preview.blockers, []);
        let change = ChangeSet {
            baselines: view.observations().values().cloned().collect(),
            operations: bigip_planner::plan(view.observations(), edits).operations,
        };
        crate::port::Transactions::units(&ordered, &change).unwrap()
    };
    let same = [
        set(&www, "data", text_value("192.0.2.10")),
        set(&external, "match-clients", text_value("any")),
    ];
    assert_eq!(planned(&same), []);
    let run = |edit: bigip_planner::Edit| {
        for unit in planned(&[edit]) {
            let outcome = crate::port::Transactions::submit(
                &ordered,
                &Call::new(),
                &unit,
                "r1",
                "a1",
                &Receipts::default(),
            );
            assert!(committed(&outcome), "{outcome:#?}");
        }
    };
    let data = |key: &ObjectRef| {
        let view = load(&ordered, &crate::Read::key(key.clone())).unwrap();
        let seen = view.observation(key).cloned().unwrap();
        (
            seen.presence.clone(),
            seen.field("data").value().map(ToString::to_string),
        )
    };
    run(set(&www, "data", text_value("192.0.2.11")));
    assert_eq!(data(&www), (Presence::Present, Some("192.0.2.11".into())));
    run(bigip_planner::Edit::Delete { key: www.clone() });
    assert_eq!(data(&www).0, Presence::Absent);
    run(bigip_planner::Edit::Delete {
        key: external.clone(),
    });
    assert_eq!(data(&external).0, Presence::Absent);
}

#[test]
fn without_a_tmsh_driver_zonerunner_is_unknown_and_the_preview_is_blocked() {
    let (_, rest) = rest(404, UNREGISTERED);
    let key = view_ref("external");
    let view = load(&rest, &crate::Read::key(key.clone())).unwrap();
    assert!(matches!(
        view.observation(&key).unwrap().presence,
        Presence::Unknown(_)
    ));
    for edit in [
        bigip_planner::Edit::Add {
            key: key.clone(),
            fields: BTreeMap::new(),
        },
        bigip_planner::Edit::Delete { key: key.clone() },
    ] {
        let preview = crate::appliance::preview(view.observations(), &[edit], Some(&rest));
        assert_eq!(
            preview.blockers[0].code,
            "bigip.preview.incomplete-baseline"
        );
        let text = &preview.blockers[0].message;
        assert!(text.contains("only a tmsh driver"), "{text}");
    }
    for kind in ["zonerunner/view", "zonerunner/record"] {
        let refused = load(&rest, &crate::Read::kind(kind)).unwrap_err();
        assert_eq!(refused.code, "bigip.zonerunner.driver");
    }
    // Configuration text never has it.
    let text = crate::codec::tmsh::read_text(
        "ltm pool /Common/p { }\n",
        "/Common",
        &ReadPlan {
            names: vec![key.clone()],
            ..ReadPlan::default()
        },
        "text",
    );
    assert_eq!(text.absent, []);
    assert!(text.joined.unread.names.contains_key(&key));
}

#[test]
fn a_kind_that_the_device_does_not_have_over_rest_is_never_absent() {
    let mapper = "Found unexpected URI tmapi_mapper/ltm/pool/~Common~x";
    let missing = "01020036:3: The requested object (/Common/x) was not found.";
    for (kind, status, text, absent) in [
        ("ltm/pool", 404, missing, true),
        ("ltm/pool", 404, "not found", true),
        ("ltm/pool", 404, UNREGISTERED, false),
        ("ltm/pool", 400, mapper, false),
        // The catalogue has no path of this kind, so only the message ID is proof.
        ("ltm/profile/mssql", 404, "not found", false),
        ("ltm/profile/mssql", 404, missing, true),
    ] {
        let key = ObjectRef::new(kind, "/Common/x");
        let view = load(&rest(status, text).1, &crate::Read::key(key.clone())).unwrap();
        let presence = &view.observation(&key).unwrap().presence;
        assert_eq!(*presence == Presence::Absent, absent, "{kind} {text}");
        assert_eq!(
            matches!(presence, Presence::Unknown(_)),
            !absent,
            "{kind} {text}"
        );
    }
    for (status, text) in [(404, UNREGISTERED), (400, mapper)] {
        let refused = load(&rest(status, text).1, &crate::Read::kind("ltm/pool")).unwrap_err();
        assert_eq!(refused.code, "bigip.rest.no-kind");
    }
}
