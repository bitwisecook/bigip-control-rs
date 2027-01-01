// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Lists and caches in each order around the drivers of a device: the same
//! types, links and errors as the drivers give, and the same writes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bigip_control::blocking::{
    Adaptor, CacheOptions, Device, Driver, Estate, ListDriver, ListRule, Providers,
};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmctl::TmctlDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::model::{self, ltm, sys};
use bigip_control::transport::{
    Connection, HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest,
};
use bigip_control::{
    Adoption, Call, Class, Delivery, Error, Kind, ObjectRef, Problem, Read, View, pool,
};
use bigip_transport_fixture::{BASE_MAC, Device as Fixture, LIST_DEVICES, Point};
use serde_json::{Value as Json, json};

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const ARCHIVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/tls-path/backup.ucs"
);

fn minutes() -> CacheOptions {
    CacheOptions::new(Duration::from_mins(5))
}

/// Each way to put two drivers and some caches together. The first is the plain
/// list.
fn trees(one: &Driver, two: &Driver) -> Vec<(&'static str, Driver)> {
    let (a, b) = (|| one.clone(), || two.clone());
    let kept = |driver: Driver| driver.cached(minutes());
    let of = |drivers: Vec<Driver>| Driver::list(drivers);
    vec![
        ("list", of(vec![a(), b()])),
        (
            "explicit ordered list",
            ListDriver::new([a(), b()], ListRule::Ordered).into(),
        ),
        ("compatibility array", [a(), b()].into()),
        ("compatibility vector", vec![a(), b()].into()),
        (
            "cache of explicit nested lists",
            kept(
                ListDriver::new(
                    [
                        ListDriver::new([a()], ListRule::Ordered),
                        ListDriver::new([b()], ListRule::Ordered),
                    ],
                    ListRule::Ordered,
                )
                .into(),
            ),
        ),
        ("cache of a list", kept(of(vec![a(), b()]))),
        ("list of a cache first", of(vec![kept(a()), b()])),
        ("list of a cache last", of(vec![a(), kept(b())])),
        ("list of caches", of(vec![kept(a()), kept(b())])),
        (
            "cache of a list of caches",
            kept(of(vec![kept(a()), kept(b())])),
        ),
        ("list of lists", of(vec![of(vec![a()]), of(vec![b()])])),
        ("list of one list", of(vec![of(vec![a(), b()])])),
        (
            "list of a cache of one list",
            of(vec![kept(of(vec![a()])), of(vec![kept(b())])]),
        ),
        ("cache of a cache", kept(kept(of(vec![a(), b()])))),
    ]
}

/// A device and its adaptor.
struct East(Adaptor, Device);

impl std::ops::Deref for East {
    type Target = Device;

    fn deref(&self) -> &Device {
        &self.1
    }
}

fn open(driver: Driver, providers: Providers) -> Result<East, Error> {
    let adaptor = Adaptor::open([("east", driver)], providers)?;
    let device = adaptor.device("east")?;
    Ok(East(adaptor, device))
}

/// A device over iControl REST with a virtual server, its client SSL profile,
/// the certificate and the key.
#[derive(Clone, Default)]
struct Shop {
    down: bool,
    asked: Arc<Mutex<usize>>,
}

impl HttpExchange for Shop {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if self.down {
            let mut problem = Problem::new(Class::Unavailable, "bigip.test.down", "no answer");
            problem.delivery = Delivery::NotSent;
            return Err(problem);
        }
        *self.asked.lock().unwrap() += 1;
        let entry = |kind: &str, name: &str, more: Json| {
            let mut entry = json!({
                "kind": kind, "name": name, "partition": "Shop",
                "fullPath": format!("/Shop/{name}"), "generation": 1,
            });
            let fields = entry.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            entry
        };
        let path = request.path.split('?').next().unwrap_or_default();
        let items = match path {
            "/mgmt/tm/ltm/virtual" => json!([entry(
                "tm:ltm:virtual:virtualstate",
                "checkout",
                json!({
                    "destination": "/Shop/192.0.2.10:443",
                    "profilesReference": {"isSubcollection": true, "items": [
                        entry("tm:ltm:virtual:profiles:profilesstate", "shop-tls",
                            json!({"context": "clientside"})),
                    ]},
                })
            )]),
            "/mgmt/tm/ltm/profile/client-ssl" => json!([entry(
                "tm:ltm:profile:client-ssl:client-sslstate",
                "shop-tls",
                json!({"certKeyChain": [
                    {"name": "shop", "cert": "/Shop/shop.crt", "key": "/Shop/shop.key"},
                ]})
            )]),
            "/mgmt/tm/sys/file/ssl-cert" => json!([entry(
                "tm:sys:file:ssl-cert:ssl-certstate",
                "shop.crt",
                json!({"fingerprint": "SHA256/00", "serialNumber": "1242546945"})
            )]),
            "/mgmt/tm/sys/file/ssl-key" => json!([entry(
                "tm:sys:file:ssl-key:ssl-keystate",
                "shop.key",
                json!({"keyType": "rsa-private"})
            )]),
            "/mgmt/tm/cm/device" => {
                json!([{"selfDevice": "true", "baseMac": "00:00:5e:00:53:01"}])
            }
            "/mgmt/tm/ltm/rule" => return Ok(reply(403, &json!({"message": "not permitted"}))),
            _ => return Ok(reply(404, &json!({"message": "not here"}))),
        };
        Ok(reply(200, &json!({"items": items})))
    }
}

fn reply(status: u16, body: &Json) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: body.to_string().into_bytes(),
    }
}

fn rest(exchange: impl HttpExchange + 'static) -> Driver {
    Driver::from(RestDriver::new(Connection::exchange(exchange)))
}

fn tmsh(device: &Fixture) -> Driver {
    Driver::from(TmshDriver::new(Connection::tmsh(device.clone())))
}

fn tls_path() -> Read {
    Read::all_of(["ltm/virtual", "ltm/rule"])
        .follow("profiles.cert-key-chain.cert")
        .follow("profiles.cert-key-chain.key")
        .partial()
}

/// Everything that a load gives, without the time of the read.
fn facts(view: &View) -> String {
    format!(
        "{:?} {:?} {:?}",
        view.observations(),
        view.refused(),
        view.coverage()
    )
}

/// Goes from the virtual server to the certificate and the key, and back.
fn walk(view: &View) -> Result<(), Error> {
    let server = model::all::<ltm::Virtual>(view)?["/Shop/checkout"];
    let links = server.profiles_links()?;
    let context = links["/Shop/shop-tls"].context()?;
    assert_eq!(context, Some(ltm::VirtualProfileContext::Clientside));
    let profile = server.profiles().of::<ltm::ProfileClientSsl>().next();
    let profile = profile.expect("a client SSL profile")?;
    let chain = profile.cert_key_chain()?;
    let entry = chain.values().next().expect("one entry");
    let certificate: sys::FileSslCert = entry.cert()?.expect("a certificate");
    let key: sys::FileSslKey = entry.key()?.expect("a key");
    assert_eq!(certificate.serial_number()?.as_deref(), Some("4A0FC301"));
    let user = certificate.used_by().into_iter().next().expect("a user");
    let user = user.owner().get::<ltm::ProfileClientSsl>();
    assert_eq!(user.and_then(|p| p.name()), Some("/Shop/shop-tls"));

    // No management interface gives the public key, so a match is an error and
    // not `false`.
    let error = certificate.matches(&key).expect_err("not given");
    assert_eq!(error.problem().code, "bigip.view.not-provided");
    // A refused kind and a kind that nobody read are errors, not empty lists.
    let refused = model::all::<ltm::Rule>(view).expect_err("refused");
    assert_eq!(refused.problem().class, Class::Denied);
    let unread = model::all::<ltm::Node>(view).expect_err("not read");
    assert_eq!(unread.problem().code, "bigip.view.not-loaded");
    Ok(())
}

#[test]
fn each_tree_keeps_the_types_the_links_and_the_errors_of_its_drivers() -> Result<(), Error> {
    let call = Call::new();
    for down in [false, true] {
        let first = Shop {
            down,
            ..Shop::default()
        };
        let second = Shop {
            asked: Arc::clone(&first.asked),
            ..Shop::default()
        };
        let mut plain = None;
        let trees = trees(&rest(first.clone()), &rest(second).named("second"));
        for (name, tree) in trees {
            let device = open(tree, Providers::in_memory())?;
            let loads = [
                device.load(&call, tls_path())?,
                device.load(&call, tls_path())?,
                device.load_fresh(&call, tls_path())?,
                device.load(&call, tls_path())?,
            ];
            for view in &loads {
                walk(view)?;
                let facts = facts(view);
                assert_eq!(*plain.get_or_insert_with(|| facts.clone()), facts, "{name}");
            }
            let names = device.names(&call, "ltm/virtual")?;
            assert_eq!(names.len(), 1, "{name}");
            // Only a cache around the whole tree answers without the device. A
            // kind that the device refused is never kept.
            let before = *first.asked.lock().unwrap();
            device.load(&call, Read::kind("ltm/virtual"))?;
            let asked = *first.asked.lock().unwrap() - before;
            if name.starts_with("cache") {
                assert_eq!(asked, 0, "{name}");
                assert!(device.caches()?.iter().any(|cache| cache.hits > 0));
            }
            if device.caches()?.is_empty() {
                assert!(asked > 0, "{name}");
            }
        }
    }
    Ok(())
}

#[test]
fn an_archive_keeps_its_links_behind_a_cache_and_in_a_list_of_one() -> Result<(), Error> {
    let archive = || {
        let driver = ArchiveDriver::new(Connection::file(ARCHIVE));
        Driver::archive(&driver, Some(Format::Ucs), None)
    };
    let read = || {
        Read::kind("ltm/virtual")
            .follow("profiles.cert-key-chain.cert")
            .follow("profiles.cert-key-chain.key")
    };
    for tree in [
        archive(),
        archive().cached(minutes()),
        Driver::list([archive().cached(minutes())]).cached(minutes()),
    ] {
        let view = open(tree, Providers::in_memory())?.load(&Call::new(), read())?;
        let server = model::all::<ltm::Virtual>(&view)?["/Shop/checkout"];
        let profile = server.profiles().of::<ltm::ProfileClientSsl>().next();
        let profile = profile.expect("a profile")?;
        let chain = profile.cert_key_chain()?;
        let entry = chain.values().next().expect("one entry");
        let (certificate, key) = (entry.cert()?.unwrap(), entry.key()?.unwrap());
        assert!(certificate.matches(&key)?);
    }
    Ok(())
}

fn checkout() -> Fixture {
    Fixture::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)]).verified()
}

fn set_ratio(device: &Device, ratio: i64) -> bigip_control::blocking::Transaction {
    let mut tx = device.transaction(Some("request"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(ratio);
    });
    tx
}

/// A new directory for a journal.
fn directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("bigip-tree-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// Leaves a run in doubt: the commit applied, and its reply was lost.
fn lose_the_reply(fixture: &Fixture, device: &Device) -> bigip_control::RunRef {
    fixture.fault_at("PATCH", "/mgmt/tm/transaction/", Point::AfterApply);
    let error = set_ratio(device, 7)
        .commit(&Call::new())
        .expect_err("the reply is lost");
    let Error::InDoubt(doubt) = error else {
        panic!("{error:?}")
    };
    doubt.run
}

/// The text of each file of a journal.
fn journal(directory: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    let mut left = vec![directory.to_path_buf()];
    while let Some(next) = left.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                left.push(path);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                out.insert(path, text);
            }
        }
    }
    out
}

#[test]
fn each_tree_writes_and_recovers_as_the_plain_list() -> Result<(), Error> {
    let call = Call::new();
    let mut plain: Option<(Json, Vec<(String, String)>)> = None;
    let count = trees(&tmsh(&checkout()), &rest(checkout())).len();
    for index in 0..count {
        let fixture = checkout();
        let (name, tree) = trees(&rest(fixture.clone()), &tmsh(&fixture)).swap_remove(index);
        let device = open(tree, Providers::in_memory())?;
        // The caches have the object before the change.
        let old = device.load(&call, vec![pool(POOL)])?;
        assert!(facts(&old).contains("Integer(2)") || facts(&old).contains("(2)"));
        let mut tx = set_ratio(&device, 7);
        tx.load(&call)?;
        let preview = tx.preview().to_json();
        let units = preview["units"].clone();
        fixture.state().log.clear();
        fixture.fault_at("PATCH", "/mgmt/tm/transaction/", Point::AfterApply);
        let Err(Error::InDoubt(doubt)) = tx.commit(&call) else {
            panic!("{name}: the reply is lost")
        };
        // The write is in doubt, so no cache answers.
        let writes: Vec<_> = device.caches()?.iter().map(|c| c.writes).collect();
        assert!(writes.iter().all(|writes| *writes > 0), "{name} {writes:?}");
        device.0.recover(&call)?;
        let outcome = device.0.run(&doubt.run.0)?.outcome(&call)?;
        assert!(outcome.is_committed(), "{name}: {outcome:?}");
        let sent: Vec<_> = {
            let log = &fixture.state().log;
            log.iter().filter(|(m, _)| m != "GET").cloned().collect()
        };
        assert_eq!(fixture.ratio(POOL, WEB1), Some(7), "{name}");
        assert!(device.caches()?.iter().all(|cache| cache.writes == 0));
        let new = device.load(&call, vec![pool(POOL)])?;
        assert_ne!(
            facts(&old),
            facts(&new),
            "{name}: the cache kept the old pool"
        );
        let writes: Vec<_> = sent.into_iter().filter(|(m, _)| m != "TMSH").collect();
        let (expected, log) = plain.get_or_insert_with(|| (units.clone(), writes.clone()));
        assert_eq!(*expected, units, "{name}");
        let shape = |log: &[(String, String)]| log.iter().map(|l| l.0.clone()).collect::<Vec<_>>();
        assert_eq!(shape(log), shape(&writes), "{name}");
    }
    Ok(())
}

#[test]
fn a_later_process_finishes_a_run_through_the_driver_that_started_it() -> Result<(), Error> {
    let call = Call::new();
    let fixture = checkout();
    let path = directory("driver");
    let both = Driver::list([rest(fixture.clone()), tmsh(&fixture)]);
    let device = open(both.clone(), Providers::journal(&path)?)?;
    let run = lose_the_reply(&fixture, &device);
    assert!(journal(&path).values().any(|t| t.contains("\"driver\"")));

    // Without the REST driver, the run stays in doubt and the error names it.
    let other = open(tmsh(&fixture), Providers::journal(&path)?)?;
    let commits = fixture.state().commits;
    let text = format!("{:?}", other.0.recover(&call));
    assert!(text.contains("bigip.recovery.driver"), "{text}");
    assert!(
        text.contains("the rest driver carries this change"),
        "{text}"
    );
    assert_eq!(fixture.state().commits, commits);

    // A cache of an earlier process does not trust its answers until the run of
    // the journal has an end.
    let tree = Driver::list([rest(fixture.clone()).cached(minutes()), tmsh(&fixture)]);
    let device = open(tree.cached(minutes()), Providers::journal(&path)?)?;
    assert!(device.caches()?.iter().all(|cache| cache.writes == 1));
    device.load(&call, vec![pool(POOL)])?;
    device.load(&call, vec![pool(POOL)])?;
    assert!(device.caches()?.iter().all(|cache| cache.entries == 0));
    device.0.recover(&call)?;
    assert!(device.0.run(&run.0)?.outcome(&call)?.is_committed());
    device.load(&call, vec![pool(POOL)])?;
    let caches = device.caches()?;
    assert!(caches.iter().all(|c| c.writes == 0), "{caches:?}");
    assert!(caches.iter().any(|c| c.entries > 0), "{caches:?}");
    std::fs::remove_dir_all(path).unwrap();
    Ok(())
}

#[test]
fn a_journal_from_before_the_names_recovers_by_the_route() -> Result<(), Error> {
    let call = Call::new();
    let fixture = checkout();
    let path = directory("old");
    let both = || Driver::list([tmsh(&fixture), rest(fixture.clone())]);
    let rest_first = Driver::list([rest(fixture.clone()), tmsh(&fixture)]);
    let device = open(rest_first, Providers::journal(&path)?)?;
    let run = lose_the_reply(&fixture, &device);
    let mut changed = 0;
    for (file, text) in journal(&path) {
        let Ok(mut value) = serde_json::from_str::<Json>(&text) else {
            continue;
        };
        for unit in value["units"].as_array_mut().into_iter().flatten() {
            let old = unit.as_object_mut().unwrap().remove("driver");
            assert_eq!(old, Some(json!("rest")));
            changed += 1;
        }
        std::fs::write(file, value.to_string()).unwrap();
    }
    assert!(changed > 0);
    let device = open(both().cached(minutes()), Providers::journal(&path)?)?;
    device.0.recover(&call)?;
    assert!(device.0.run(&run.0)?.outcome(&call)?.is_committed());
    std::fs::remove_dir_all(path).unwrap();
    Ok(())
}

#[test]
fn an_adoption_records_the_live_object_and_not_the_kept_one() -> Result<(), Error> {
    let fixture = checkout();
    let device = open(
        rest(fixture.clone()).cached(minutes()),
        Providers::in_memory(),
    )?;
    let accepting = Call::new().accept_kept(Duration::MAX);
    let reviewed = device.load(&accepting, vec![pool(POOL)])?;
    // Another program changes the pool, and the cache does not know it.
    let other = open(rest(fixture.clone()), Providers::in_memory())?;
    set_ratio(&other, 9).commit(&Call::new())?;
    let kept = device.load(&accepting, vec![pool(POOL)])?;
    assert_eq!(facts(&kept), facts(&reviewed));

    let adoption = Adoption {
        owner: "shop".into(),
        managed: vec!["members".into()],
        actor: "ops@example.net".into(),
        approval: "CHG-1".into(),
    };
    let error = device
        .adopt(&accepting, &[pool(POOL)], &adoption, Some(&reviewed))
        .expect_err("the object changed after the review");
    assert_eq!(error.problem().code, "bigip.adopt.changed");
    let claims = device.adopt(&accepting, &[pool(POOL)], &adoption, None)?;
    let live = other.adopt(&Call::new(), &[pool(POOL)], &adoption, None)?;
    assert_eq!(claims[0].digest, live[0].digest);
    assert_eq!(claims[0].revision, live[0].revision);
    Ok(())
}

#[test]
fn an_estate_uses_kept_answers_only_as_young_as_the_caller_permits() -> Result<(), Error> {
    let call = Call::new();
    let fixture = checkout();
    let device = open(
        rest(fixture.clone()).cached(minutes()),
        Providers::in_memory(),
    )?;
    let estate = Estate::new(device.0.clone(), vec![]);
    let first = estate
        .load(&call, vec![pool(POOL)])
        .remove("east")
        .unwrap()?;
    let other = open(rest(fixture.clone()), Providers::in_memory())?;
    set_ratio(&other, 9).commit(&call)?;

    let kept = |view: &View| facts(view) == facts(&first);
    let minute = Duration::from_mins(1);
    assert!(kept(&estate.load(&call, vec![pool(POOL)])["east"].clone()?));
    assert!(kept(
        &estate.load_kept(&call, vec![pool(POOL)], minute)["east"].clone()?
    ));
    assert!(!kept(
        &estate.load_fresh(&call, vec![pool(POOL)])["east"].clone()?
    ));

    let asked = || fixture.state().log.len();
    assert_eq!(device.names(&call, "ltm/pool")?, [pool(POOL)]);
    let before = asked();
    assert_eq!(device.names_kept(&call, "ltm/pool", minute)?, [pool(POOL)]);
    assert_eq!(asked(), before);
    assert_eq!(device.names_fresh(&call, "ltm/pool")?, [pool(POOL)]);
    assert!(asked() > before);
    Ok(())
}

/// The same configuration on a device with another base MAC.
struct Elsewhere(Fixture);

impl HttpExchange for Elsewhere {
    fn protects_secrets(&self) -> bool {
        true
    }

    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.path.starts_with("/mgmt/tm/cm/device?") {
            let device = json!([{"selfDevice": "true", "baseMac": "00:00:5e:00:53:99"}]);
            return Ok(reply(200, &json!({"items": device})));
        }
        self.0.exchange(call, request)
    }
}

/// A device whose account sees no device object, and this base MAC of the
/// hardware.
#[derive(Clone)]
struct Hidden(Fixture, Option<&'static str>);

impl HttpExchange for Hidden {
    fn protects_secrets(&self) -> bool {
        true
    }

    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        match (request.path.as_str(), self.1) {
            (path, _) if path.starts_with("/mgmt/tm/cm/device?") => Ok(reply(200, &json!({}))),
            ("/mgmt/tm/sys/hardware", Some(mac)) => {
                let platform = json!({"baseMac": {"description": mac}});
                let platform = json!({"platform/0": {"nestedStats": {"entries": platform}}});
                let hardware = json!({
                    "chassis": {"nestedStats": {"entries": {"registrationKey": {"description": "-"}}}},
                    "platform": {"nestedStats": {"entries": platform}},
                });
                Ok(reply(200, &json!({"entries": hardware})))
            }
            _ => self.0.exchange(call, request),
        }
    }
}

impl TmshCarrier for Hidden {
    fn protects_replies(&self) -> bool {
        true
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let stdout = match (request.command.as_deref(), self.1) {
            (Some(LIST_DEVICES), _) => String::new(),
            (Some("show /sys hardware field-fmt"), Some(mac)) => format!(
                "sys hardware chassis-information {{\n    registration-key -\n}}\n\
                 sys hardware platform {{\n    base-mac {mac}\n}}\n"
            ),
            _ => return self.0.run(call, request),
        };
        Ok(TmshReply {
            exit: Some(0),
            stdout,
            ..TmshReply::default()
        })
    }
}

#[test]
fn an_account_without_the_device_list_shows_its_device_by_the_hardware() -> Result<(), Error> {
    for (mac, code) in [
        (Some(BASE_MAC), None),
        (
            Some("00:00:5e:00:53:99"),
            Some("bigip.device.identity-changed"),
        ),
        (Some("-"), Some("bigip.device.identity-unknown")),
        (None, Some("bigip.device.identity-unknown")),
    ] {
        for over_tmsh in [true, false] {
            let fixture = checkout();
            let hidden = Hidden(fixture.clone(), mac);
            let drivers = if over_tmsh {
                let first = Driver::from(TmshDriver::new(Connection::tmsh(hidden)));
                [first, rest(fixture.clone())]
            } else {
                [rest(hidden), tmsh(&fixture)]
            };
            let device = open(Driver::list(drivers), Providers::in_memory())?;
            let written = set_ratio(&device, 7).commit(&Call::new());
            let found = written.as_ref().err().map(|e| e.problem().code.clone());
            assert_eq!(found.as_deref(), code, "{mac:?} {over_tmsh}: {written:?}");
            assert_eq!(fixture.state().commits, u32::from(code.is_none()));
        }
    }
    Ok(())
}

#[test]
fn two_drivers_of_two_devices_are_refused_before_a_write_at_each_depth() -> Result<(), Error> {
    let (one, two) = (checkout(), checkout());
    for (name, tree) in trees(
        &rest(one.clone()),
        &rest(Elsewhere(two.clone())).named("two"),
    ) {
        let device = open(tree, Providers::in_memory())?;
        let error = set_ratio(&device, 7).commit(&Call::new());
        let error = error.expect_err("two devices");
        assert_eq!(
            error.problem().code,
            "bigip.device.identity-changed",
            "{name}: {error:?}"
        );
    }
    assert_eq!((one.state().commits, two.state().commits), (0, 0));
    Ok(())
}

#[test]
fn a_driver_that_cannot_name_its_device_writes_only_alone() -> Result<(), Error> {
    let fixture = checkout();
    let hidden = || rest(Hidden(fixture.clone(), None)).named("partition-admin");
    let trees = [
        Driver::list([hidden(), tmsh(&fixture)]),
        Driver::list([Driver::list([hidden()]).cached(minutes()), tmsh(&fixture)]),
    ];
    for both in trees {
        let device = open(both, Providers::in_memory())?;
        let error = format!("{:?}", set_ratio(&device, 7).commit(&Call::new()));
        for text in [
            "bigip.device.identity-unknown",
            "the partition-admin driver cannot show which device it reaches",
            "its account sees no device in the list of /cm device",
        ] {
            assert!(error.contains(text), "{error}");
        }
    }
    assert_eq!(fixture.state().commits, 0);
    let alone = open(rest(Hidden(fixture.clone(), None)), Providers::in_memory())?;
    assert!(set_ratio(&alone, 7).commit(&Call::new())?.is_committed());
    Ok(())
}

#[test]
fn a_tree_that_cannot_work_is_refused_when_it_opens() {
    let fixture = checkout();
    let archive = || Driver::from(Connection::file(ARCHIVE));
    let login = Connection::exchange(fixture.clone()).with_account("admin");
    let shell = || Connection::shell_over_rest(&login).unwrap();
    let none: [Driver; 0] = [];
    let trees = [
        ("no driver", Driver::list(none)),
        (
            "the name rest",
            Driver::list([
                rest(fixture.clone()),
                Driver::list([tmsh(&fixture), rest(fixture.clone())]),
            ]),
        ),
        (
            "an archive must be the only driver",
            Driver::list([rest(fixture.clone()), archive().cached(minutes())]),
        ),
        (
            "has a name",
            Driver::list([rest(fixture.clone()), tmsh(&fixture)]).named("both"),
        ),
        (
            "has a shell",
            rest(fixture.clone()).cached(minutes()).with_shell(shell()),
        ),
        (
            "only a tmctl driver",
            Driver::from(TmctlDriver::new(shell())).cached(minutes()),
        ),
    ];
    for (expected, tree) in trees {
        let error = open(tree, Providers::in_memory()).err().expect(expected);
        assert_eq!(error.problem().class, Class::Invalid, "{expected}");
        let message = &error.problem().message;
        assert!(message.contains(expected), "{expected}: {message}");
    }
}

#[test]
fn a_list_of_one_driver_is_that_driver() -> Result<(), Error> {
    let fixture = checkout();
    let driver = ListDriver::new([tmsh(&fixture)], ListRule::Ordered);
    let adaptor = Adaptor::open([("east", driver)], Providers::in_memory())?;
    adaptor
        .device("east")?
        .load(&Call::new(), vec![pool(POOL)])?;
    let asked = |text: &str| fixture.state().log.iter().any(|(_, c)| c.contains(text));
    assert!(asked("ltm pool") && !asked("cm device"));
    Ok(())
}

/// A device with one certificate, whose shell can be out of order. REST gives the
/// generation and the subject.
#[derive(Clone)]
struct Certificate {
    shell_works: Arc<Mutex<bool>>,
    rest: Arc<Mutex<(u64, &'static str)>>,
}

impl HttpExchange for Certificate {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if !request
            .path
            .starts_with("/mgmt/tm/sys/file/ssl-cert/~Shop~shop.crt")
        {
            return Shop::default().exchange(call, request);
        }
        let (generation, subject) = *self.rest.lock().unwrap();
        let certificate = json!({
            "kind": "tm:sys:file:ssl-cert:ssl-certstate", "name": "shop.crt",
            "partition": "Shop", "fullPath": "/Shop/shop.crt", "generation": generation,
            "subject": subject,
        });
        Ok(reply(200, &certificate))
    }
}

impl TmshCarrier for Certificate {
    fn protects_replies(&self) -> bool {
        true
    }

    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap_or_default();
        if !*self.shell_works.lock().unwrap() {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.test.down",
                "no answer",
            ));
        }
        let stdout = if command.contains("sys hardware") {
            format!("sys hardware platform {{\n    base-mac {BASE_MAC}\n}}\n")
        } else if command.contains("list sys file ssl-cert") {
            "sys file ssl-cert /Shop/shop.crt {\n    public-key RSA\n    subject CN=a\n}\n".into()
        } else {
            String::new()
        };
        Ok(TmshReply {
            exit: Some(0),
            stdout,
            ..TmshReply::default()
        })
    }
}

#[test]
fn an_adoption_is_not_stale_when_the_second_driver_fails() -> Result<(), Error> {
    let source = Certificate {
        shell_works: Arc::new(Mutex::new(true)),
        rest: Arc::new(Mutex::new((1, "CN=a"))),
    };
    let tmsh = Driver::from(TmshDriver::new(Connection::tmsh(source.clone())));
    let device = open(
        Driver::list([rest(source.clone()), tmsh]),
        Providers::in_memory(),
    )?;
    let key = ObjectRef::new(Kind::new("sys/file/ssl-cert"), "/Shop/shop.crt");
    let adoption = Adoption {
        owner: "shop".into(),
        managed: vec!["subject".into()],
        actor: "ops@example.net".into(),
        approval: "CHG-1".into(),
    };
    let call = Call::new();
    let read = || device.load(&call, vec![key.clone()]);
    let adopt =
        |view: &View| device.adopt(&call, std::slice::from_ref(&key), &adoption, Some(view));
    let set_shell = |works: bool| *source.shell_works.lock().unwrap() = works;

    let whole = read()?;
    let from_tmsh = &whole.observation(&key).unwrap().sources;
    assert_eq!(&*from_tmsh["public-key"].source, "tmsh");
    adopt(&whole)?;
    set_shell(false);
    adopt(&whole)?;
    let without_shell = read()?;
    adopt(&without_shell)?;
    set_shell(true);
    adopt(&without_shell)?;

    // A value of the first driver, or only its revision, still shows a change.
    for changed in [(1, "CN=b"), (2, "CN=a")] {
        *source.rest.lock().unwrap() = changed;
        for view in [&whole, &without_shell] {
            let error = adopt(view).expect_err("the certificate changed");
            assert_eq!(error.problem().code, "bigip.adopt.changed");
        }
    }
    Ok(())
}
