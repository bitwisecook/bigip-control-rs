// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each plain option of a pool and of a virtual server over REST and over tmsh:
//! a create, an empty second preview, a change, a clear, and exact reverts.

use std::collections::BTreeMap;

use bigip_control::blocking::{self, Driver, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Edit, Error, ObjectRef, Read};
use bigip_object::Value;
use bigip_transport_fixture::Device;
use serde_json::Value as Json;

const POOL: &str = "ltm/pool";
const VIRTUAL: &str = "ltm/virtual";
const NEW: &str = "/P/new";

/// What takes an option away.
#[derive(Clone, Copy, PartialEq)]
enum Clear {
    /// The default of the device, or the word `none`.
    Works,
    /// The device takes the value from the destination of a new object, so a clear
    /// has no value to write.
    NoDefault,
}
use Clear::{NoDefault, Works};

type Row = (&'static str, &'static str, &'static str, Clear);

/// The field, two values that are not the default, and its clear.
const POOL_OPTIONS: &[Row] = &[
    ("allow-nat", "no", "yes", Works),
    ("allow-snat", "no", "yes", Works),
    ("autoscale-group-id", "group-a", "group-b", Works),
    ("description", "one", "two words", Works),
    ("gateway-failsafe-device", "/Common/a", "/Common/b", Works),
    ("ignore-persisted-weight", "enabled", "disabled", Works),
    ("ip-tos-to-client", "18", "mimic", Works),
    ("ip-tos-to-server", "18", "mimic", Works),
    ("link-qos-to-client", "3", "5", Works),
    ("link-qos-to-server", "3", "5", Works),
    ("min-active-members", "1", "2", Works),
    ("min-up-members", "1", "2", Works),
    ("min-up-members-action", "reboot", "restart-all", Works),
    ("min-up-members-checking", "enabled", "disabled", Works),
    ("queue-depth-limit", "10", "20", Works),
    ("queue-on-connection-limit", "enabled", "disabled", Works),
    ("queue-time-limit", "10", "20", Works),
    ("reselect-tries", "1", "2", Works),
    ("service-down-action", "reset", "reselect", Works),
    ("slow-ramp-time", "0", "30", Works),
];

const VIRTUAL_OPTIONS: &[Row] = &[
    ("acmev2-challenge", "enabled", "disabled", Works),
    ("address-status", "no", "yes", Works),
    ("auto-lasthop", "enabled", "disabled", Works),
    ("cmp-enabled", "no", "yes", Works),
    ("connection-limit", "100", "200", Works),
    ("default-pool", "/P/a", "/P/b", Works),
    ("description", "one", "two words", Works),
    ("eviction-protected", "enabled", "disabled", Works),
    (
        "fallback-persistence",
        "/Common/source_addr",
        "/Common/dest_addr",
        Works,
    ),
    ("flow-eviction-policy", "/P/a", "/P/b", Works),
    ("fw-enforced-policy", "/P/a", "/P/b", Works),
    ("fw-staged-policy", "/P/a", "/P/b", Works),
    ("gtm-score", "10", "20", Works),
    ("last-hop-pool", "/P/a", "/P/b", Works),
    ("mask", "255.255.255.0", "any", NoDefault),
    ("mirror", "enabled", "disabled", Works),
    ("nat64", "enabled", "disabled", Works),
    ("per-flow-request-access-policy", "/P/a", "/P/b", Works),
    ("rate-class", "/P/a", "/P/b", Works),
    ("rate-limit", "100", "200", Works),
    ("rate-limit-dst-mask", "24", "16", Works),
    ("rate-limit-mode", "source", "destination", Works),
    ("rate-limit-src-mask", "24", "16", Works),
    ("serverssl-use-sni", "enabled", "disabled", Works),
    ("service-down-immediate-action", "drop", "reset", Works),
    ("service-policy", "/P/a", "/P/b", Works),
    ("snatpool", "/P/a", "/P/b", Works),
    ("source-port", "change", "preserve-strict", Works),
    ("translate-address", "disabled", "enabled", NoDefault),
    ("translate-port", "disabled", "enabled", NoDefault),
    ("transparent-nexthop", "/Common/a", "/Common/b", Works),
];

/// The types of a virtual server, which only a create sets.
const TYPES: [&str; 5] = [
    "dhcp-relay",
    "internal",
    "ip-forward",
    "l2-forward",
    "reject",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Rest,
    Tmsh,
}

struct Lab {
    device: Device,
    adaptor: blocking::Adaptor,
    key: ObjectRef,
    call: Call,
}

impl Lab {
    fn new(route: Route, kind: &str) -> Result<Self, Error> {
        let device = Device::with_pool("/P/a", &[("/P/web1:8443", 1)]).verified();
        let driver = match route {
            Route::Rest => Driver::from(RestDriver::new(Connection::exchange(device.clone()))),
            Route::Tmsh => Driver::from(TmshDriver::new(Connection::tmsh(device.clone()))),
        };
        let adaptor = blocking::Adaptor::open(
            [("east-a", Drivers::from([driver]))],
            Providers::in_memory(),
        )?;
        Ok(Self {
            device,
            adaptor,
            key: ObjectRef::new(kind, NEW),
            call: Call::new(),
        })
    }

    fn draft(&self, edit: impl FnOnce(&mut blocking::Transaction)) -> blocking::Transaction {
        let mut tx = self.adaptor.device("east-a").unwrap().transaction(None);
        edit(&mut tx);
        tx.accept_irreversible();
        tx
    }

    /// Commits the edit, then checks that the same edit has nothing to do.
    fn commit(
        &self,
        edit: impl Fn(&mut blocking::Transaction),
        again: impl FnOnce(&mut blocking::Transaction),
    ) -> Result<blocking::CommitOutcome, Error> {
        let outcome = self.draft(&edit).commit(&self.call)?;
        assert!(outcome.is_committed(), "{outcome:?}");
        let mut second = self.draft(again);
        second.load(&self.call)?;
        let preview = second.preview();
        assert_eq!(preview.to_json()["units"], serde_json::json!([]));
        Ok(outcome)
    }

    fn create(&self, options: &[(&str, Value)]) -> Result<blocking::CommitOutcome, Error> {
        let mut fields: Vec<(String, Value)> = Vec::new();
        if self.key.kind.path() == VIRTUAL {
            fields.push(("destination".into(), "192.0.2.10:443".into()));
        }
        fields.extend(options.iter().map(|(n, v)| ((*n).to_owned(), v.clone())));
        self.commit(
            |tx| tx.add(&self.key, fields.clone()),
            |tx| {
                for (name, value) in options {
                    tx.set(&self.key, &[name], value.clone());
                }
            },
        )
    }

    fn set(&self, field: &str, value: &Value) -> Result<blocking::CommitOutcome, Error> {
        let edit = |tx: &mut blocking::Transaction| tx.set(&self.key, &[field], value.clone());
        self.commit(edit, edit)
    }

    /// The object as the device has it, without its generation.
    fn stored(&self) -> Option<Json> {
        let state = self.device.state();
        let mut object = match &*self.key.kind.path() {
            POOL => state.pool(NEW),
            _ => state.virtual_server(NEW),
        }?;
        object.as_object_mut()?.remove("generation");
        Some(object)
    }
}

fn value(field: &str, text: &str) -> Value {
    let kind = bigip_adaptor::schema();
    let known = [POOL, VIRTUAL]
        .iter()
        .find_map(|path| kind.get(&(*path).into())?.get(field));
    match known.map(|known| &known.form) {
        Some(bigip_object::Form::Integer) => Value::Integer(text.parse().unwrap()),
        _ => text.into(),
    }
}

fn each(mut check: impl FnMut(&Lab, Row) -> Result<(), Error>) {
    for route in [Route::Rest, Route::Tmsh] {
        for (kind, rows) in [(POOL, POOL_OPTIONS), (VIRTUAL, VIRTUAL_OPTIONS)] {
            for row in rows {
                let lab = Lab::new(route, kind).unwrap();
                if let Err(error) = check(&lab, *row) {
                    panic!("{route:?} {kind} {}: {error:?}", row.0);
                }
            }
        }
    }
}

#[test]
fn each_option_goes_in_a_create_and_the_revert_removes_the_object() {
    each(|lab, (field, one, _, _)| {
        let outcome = lab.create(&[(field, value(field, one))])?;
        assert!(lab.stored().is_some());
        assert!(outcome.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), None);
        Ok(())
    });
}

#[test]
fn each_option_changes_and_its_revert_is_exact() {
    each(|lab, (field, one, two, _)| {
        lab.create(&[(field, value(field, one))])?;
        let before = lab.stored();
        let outcome = lab.set(field, &value(field, two))?;
        assert_ne!(lab.stored(), before, "{field}");
        assert!(outcome.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), before, "{field}");
        Ok(())
    });
}

/// An object that has none of the options takes each, and the revert gives the
/// object that was there.
#[test]
fn an_option_on_an_object_without_it_has_an_exact_revert() {
    each(|lab, (field, one, _, _)| {
        lab.create(&[])?;
        let before = lab.stored();
        let outcome = lab.set(field, &value(field, one))?;
        assert_ne!(lab.stored(), before, "{field}");
        assert!(outcome.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), before, "{field}");
        Ok(())
    });
}

#[test]
fn a_clear_gives_the_default_and_its_revert_is_exact() {
    each(|lab, (field, one, _, clear)| {
        lab.create(&[])?;
        let plain = lab.stored();
        lab.set(field, &value(field, one))?;
        let before = lab.stored();
        let edit = |tx: &mut blocking::Transaction| tx.clear(&lab.key, &[field]);
        if clear == NoDefault {
            let error = lab.draft(edit).commit(&lab.call).expect_err(field);
            assert_eq!(error.problem().class, Class::Unsupported, "{field}");
            assert_eq!(lab.stored(), before, "{field}");
            return Ok(());
        }
        let outcome = lab.commit(edit, edit)?;
        assert_eq!(lab.stored(), plain, "{field}");
        assert!(outcome.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), before, "{field}");
        Ok(())
    });
}

#[test]
fn none_on_a_reference_that_is_not_there_is_no_change() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        let lab = Lab::new(route, VIRTUAL)?;
        lab.create(&[("default-pool", "none".into())])?;
        for field in ["default-pool", "service-policy", "snatpool"] {
            let mut tx = lab.draft(|tx| tx.set(&lab.key, &[field], "none".into()));
            tx.load(&lab.call)?;
            assert_eq!(
                tx.preview().to_json()["units"],
                serde_json::json!([]),
                "{field}"
            );
        }
        lab.set("default-pool", &"/P/a".into())?;
        lab.set("default-pool", &"none".into())?;
        assert!(lab.stored().unwrap().get("pool").is_none());
    }
    Ok(())
}

/// The translation has one field in a plan, whichever name the edit has.
#[test]
fn a_snat_pool_is_written_as_the_translation() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        let lab = Lab::new(route, VIRTUAL)?;
        lab.create(&[("snat", "automap".into())])?;
        let automap = lab.stored();
        // An automap has no SNAT pool to take away.
        let mut tx = lab.draft(|tx| tx.clear(&lab.key, &["snatpool"]));
        tx.load(&lab.call)?;
        assert_eq!(tx.preview().to_json()["units"], serde_json::json!([]));
        let outcome = lab.set("snatpool", &"/P/addresses".into())?;
        let native = &lab.stored().unwrap()["sourceAddressTranslation"];
        assert_eq!(
            *native,
            serde_json::json!({"type": "snat", "pool": "/P/addresses"})
        );
        assert!(outcome.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), automap);

        let mut both = lab.draft(|tx| {
            tx.set(&lab.key, &["snatpool"], "/P/addresses".into());
            tx.set(&lab.key, &["snat"], "none".into());
        });
        let error = both.commit(&lab.call).expect_err("two translations");
        assert_eq!(error.problem().class, Class::Unsupported);
        assert_eq!(lab.stored(), automap);
    }
    Ok(())
}

#[test]
fn a_create_leaves_out_what_a_new_virtual_server_has() -> Result<(), Error> {
    let lab = Lab::new(Route::Tmsh, VIRTUAL)?;
    let none = || Value::from("none");
    lab.create(&[
        ("default-pool", none()),
        ("ip-forward", Value::Flag(true)),
        ("reject", Value::Flag(false)),
        ("service-policy", none()),
    ])?;
    let log = lab.device.state().log.clone();
    let create = "create ltm virtual /P/new { destination 192.0.2.10:443 ip-forward }";
    assert!(log.iter().any(|(_, text)| text.contains(create)), "{log:?}");
    Ok(())
}

/// BIG-IP gives a network destination and port 0 no translation, so a create sends
/// the value that the program gave, also where it is the usual one.
#[test]
fn a_create_sends_the_translation_that_was_given() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        for given in [false, true] {
            let lab = Lab::new(route, VIRTUAL)?;
            let mut fields: Vec<(String, Value)> = vec![
                ("destination".into(), "192.0.2.0:0".into()),
                ("mask".into(), "255.255.255.0".into()),
            ];
            if given {
                fields.push(("translate-address".into(), "enabled".into()));
                fields.push(("translate-port".into(), "enabled".into()));
            }
            let mut tx = lab.draft(|tx| tx.add(&lab.key, fields.clone()));
            assert!(tx.commit(&lab.call)?.is_committed());
            let stored = lab.stored().unwrap();
            let want = if given { "enabled" } else { "disabled" };
            assert_eq!(stored["translateAddress"], want);
            assert_eq!(stored["translatePort"], want);
        }
    }
    Ok(())
}

/// A new virtual server for IPv6 has the source `::/0`, so a clear of the source
/// has no value to write.
#[test]
fn the_source_follows_the_destination() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        let lab = Lab::new(route, VIRTUAL)?;
        let destination = ("destination".to_owned(), "2001:db8::10.80".into());
        let mut tx = lab.draft(|tx| tx.add(&lab.key, vec![destination.clone()]));
        assert!(tx.commit(&lab.call)?.is_committed());
        assert_eq!(lab.stored().unwrap()["source"], "::/0");
        let mut tx = lab.draft(|tx| tx.clear(&lab.key, &["source"]));
        assert!(tx.commit(&lab.call).is_err());
        assert_eq!(lab.stored().unwrap()["source"], "::/0");
    }
    Ok(())
}

/// tmsh lists the hidden profile of the ACME challenge. It is not one of the
/// profiles of the program.
#[test]
fn the_acme_challenge_is_no_profile_over_tmsh() -> Result<(), Error> {
    let lab = Lab::new(Route::Tmsh, VIRTUAL)?;
    lab.create(&[("acmev2-challenge", "enabled".into())])?;
    let device = lab.adaptor.device("east-a")?;
    let view = device.load(&lab.call, Read::keys([lab.key.clone()]))?;
    let found = view.observation(&lab.key).unwrap();
    let names: Vec<_> = found.parts.keys().collect();
    assert!(!names.iter().any(|name| name.contains("acme")), "{names:?}");
    Ok(())
}

#[test]
fn a_rate_limit_of_zero_is_no_limit() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        for zero in [Value::Integer(0), "0".into()] {
            let lab = Lab::new(route, VIRTUAL)?;
            lab.create(&[])?;
            let mut tx = lab.draft(|tx| tx.set(&lab.key, &["rate-limit"], zero.clone()));
            tx.load(&lab.call)?;
            assert_eq!(tx.preview().to_json()["units"], serde_json::json!([]));
            lab.set("rate-limit", &Value::Integer(100))?;
        }
    }
    Ok(())
}

#[test]
fn a_type_is_set_only_at_creation() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        for field in TYPES {
            let lab = Lab::new(route, VIRTUAL)?;
            lab.create(&[(field, Value::Flag(true))])?;
            let error = lab
                .draft(|tx| tx.set(&lab.key, &[field], Value::Flag(false)))
                .commit(&lab.call)
                .expect_err(field);
            let text = error.problem().to_string();
            assert!(text.contains("only at creation"), "{field}: {text}");

            let lab = Lab::new(route, VIRTUAL)?;
            lab.create(&[(field, Value::Flag(false))])?;
        }
    }
    Ok(())
}

/// `traffic-matching-criteria` takes the place of the destination. Each scalar field of the catalogue is in a table of this file, or here with
/// the test that has it.
#[test]
fn no_option_of_the_catalogue_is_without_a_test() {
    let elsewhere = [
        "destination",
        "enabled",
        "ip-protocol",
        "load-balancing-mode",
        "members",
        "monitor",
        "profiles",
        "rules",
        "snat",
        "source",
        "source-address-translation",
        "traffic-matching-criteria",
        "vlans",
        "vlans-enabled",
    ];
    for (kind, rows) in [(POOL, POOL_OPTIONS), (VIRTUAL, VIRTUAL_OPTIONS)] {
        let schema = bigip_adaptor::schema().get(&kind.into()).unwrap();
        let missing: Vec<_> = schema
            .fields
            .iter()
            .map(|field| &*field.name)
            .filter(|name| {
                !rows.iter().any(|row| row.0 == *name)
                    && !TYPES.contains(name)
                    && !elsewhere.contains(name)
            })
            .collect();
        assert_eq!(missing, [""; 0], "{kind}");
    }
}

/// BIG-IP switches the ACME challenge off when a write replaces the whole list of
/// profiles (WB-075). So a profile is an entry that is added or deleted, and a write
/// of the list is refused.
#[test]
fn a_change_of_the_profiles_never_writes_the_whole_list() -> Result<(), Error> {
    for (route, add, delete) in [
        (Route::Rest, "POST", "DELETE"),
        (Route::Tmsh, "profiles add {", "profiles delete {"),
    ] {
        let lab = Lab::new(route, VIRTUAL)?;
        lab.create(&[("acmev2-challenge", "enabled".into())])?;
        lab.device
            .add_virtual(NEW, &["/Common/tcp", "/Common/http"]);
        let profile = |name: &str| lab.key.clone().part("ltm/virtual/profiles", name);
        let mut tx = lab.draft(|tx| {
            tx.delete(&profile("/Common/tcp"));
            tx.add(&profile("/Common/f5-tcp-progressive"), vec![]);
        });
        tx.load(&lab.call)?;
        assert!(tx.preview().is_ready(), "{:?}", tx.preview().blockers);
        let steps = tx.preview().to_json()["units"][0]["steps"].to_string();
        assert!(steps.contains(add) && steps.contains(delete), "{steps}");
        assert!(!steps.contains("PATCH") && !steps.contains("replace-all-with"));

        let list = Value::List(vec!["/Common/tcp".into(), "/Common/http".into()]);
        let mut tx = lab.draft(|tx| tx.set(&lab.key, &["profiles"], list));
        tx.load(&lab.call)?;
        let [problem] = &tx.preview().blockers[..] else {
            panic!("{:?}", tx.preview().blockers);
        };
        assert_eq!(problem.code, "bigip.preview.opaque");
        assert!(
            problem.message.contains("ltm/virtual/profiles"),
            "{problem}"
        );
    }
    Ok(())
}

fn policy(key: &ObjectRef, name: &str) -> ObjectRef {
    key.clone().part("ltm/virtual/policies", name)
}

/// The capability record for a profile does not permit an LTM policy.
#[test]
fn an_ltm_policy_of_a_virtual_server_needs_a_record_of_its_own() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        let lab = Lab::new(route, VIRTUAL)?;
        lab.create(&[])?;
        let mut tx = lab.draft(|tx| tx.add(&policy(&lab.key, "/P/routing"), []));
        tx.load(&lab.call)?;
        let [problem] = &tx.preview().blockers[..] else {
            panic!("{:?}", tx.preview().blockers);
        };
        assert_eq!(problem.code, "bigip.qualify.capability");
        let text = "add-part of ltm/virtual/policies";
        assert!(problem.message.contains(text), "{problem}");
    }
    Ok(())
}

#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE with add-part and remove-part of ltm/virtual/policies on route:rest-part:1 and route:tmsh-transaction:1"]
fn an_ltm_policy_is_attached_and_detached_as_an_entry() -> Result<(), Error> {
    for route in [Route::Rest, Route::Tmsh] {
        let lab = Lab::new(route, VIRTUAL)?;
        let first = policy(&lab.key, "/P/routing");
        let second = policy(&lab.key, "/P/add-headers");
        let attached = || -> Result<Vec<ObjectRef>, Error> {
            let device = lab.adaptor.device("east-a")?;
            let view = device.load(&lab.call, Read::keys([lab.key.clone()]))?;
            let parts = view.observation(&lab.key).unwrap().parts.values();
            let parts = parts.map(|part| part.key.clone());
            Ok(parts.filter(|key| key.kind == first.kind).collect())
        };
        let ensure = |tx: &mut blocking::Transaction, key: &ObjectRef| {
            tx.push(Edit::Ensure {
                key: key.clone(),
                fields: BTreeMap::new(),
            });
        };
        let destination: (String, Value) = ("destination".into(), "192.0.2.10:443".into());
        let made = lab.commit(
            |tx| {
                tx.add(&lab.key, [destination.clone()]);
                tx.add(&first, []);
            },
            |tx| ensure(tx, &first),
        )?;
        assert_eq!(attached()?, std::slice::from_ref(&first), "{route:?}");
        let before = lab.stored();
        let change = lab.commit(
            |tx| {
                tx.add(&second, []);
                tx.delete(&first);
            },
            |tx| ensure(tx, &second),
        )?;
        assert_eq!(attached()?, std::slice::from_ref(&second), "{route:?}");
        assert!(change.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), before, "{route:?}");
        assert!(made.revert(&lab.call)?.is_committed());
        assert_eq!(lab.stored(), None);
    }
    Ok(())
}
