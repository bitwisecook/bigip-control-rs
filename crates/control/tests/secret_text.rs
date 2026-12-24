// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! No preview, stored preview, journal or error repeats a secret that a view
//! has in a property without a description or in a nested block.

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::{Connection, TmshCarrier, TmshReply, TmshRequest};
use bigip_control::{Call, ObjectRef, Problem, Read};
use bigip_execution::{MemoryStore, Store};
use bigip_transport_fixture::Device as Fixture;
use serde_json::json;

const SECRET: &str = "hunter2";
const TEXT: &str = "    new-block {\n        new-password hunter2\n        list {\n            one {\n                api-key hunter2\n            }\n        }\n    }\n    new-secret hunter2\n";

/// A device whose pool has the text in it.
struct Newer(Fixture);

impl TmshCarrier for Newer {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let mut reply = self.0.run(call, request)?;
        if reply.stdout.starts_with("ltm pool ") {
            let end = reply.stdout.find('\n').unwrap() + 1;
            reply.stdout.insert_str(end, TEXT);
        }
        Ok(reply)
    }
}

fn open(source: &str, store: &Arc<MemoryStore>) -> (Device, ObjectRef) {
    let fixture = Fixture::with_pool("/P/shop", &[("/P/a:80", 1)]);
    let providers = Providers::store(store.clone());
    let pool = ObjectRef::new("ltm/pool", "/P/shop");
    let (adaptor, key) = match source {
        "rest" => {
            let secret = json!({
                "newBlock": {"newPassword": SECRET, "list": [{"apiKey": SECRET}]},
                "newSecret": SECRET,
            });
            let key = ObjectRef::new("ltm/profile/http", "/P/own");
            fixture.add_object("ltm/profile/http", "/P/own", &secret);
            let rest = RestDriver::new(Connection::exchange(fixture));
            (Adaptor::open([("east", rest)], providers), key)
        }
        "tmsh" => {
            let tmsh = TmshDriver::new(Connection::tmsh(Newer(fixture)));
            (Adaptor::open([("east", tmsh)], providers), pool)
        }
        _ => {
            let text = format!("ltm pool /P/shop {{\n{TEXT}}}\n");
            let driver = ArchiveDriver::new(Connection::bytes("archive", text.into_bytes()));
            let driver = Driver::archive(&driver, Some(Format::Scf), None);
            (Adaptor::open([("east", driver)], providers), pool)
        }
    };
    (adaptor.unwrap().device("east").unwrap(), key)
}

#[test]
fn a_change_beside_a_secret_never_repeats_it() {
    let call = Call::new();
    for source in ["rest", "tmsh", "archive"] {
        let (block, word) = match source {
            "rest" => ("newBlock", "newSecret"),
            _ => ("new-block", "new-secret"),
        };
        for edit in ["description", block, word, "delete"] {
            let store = Arc::new(MemoryStore::default());
            let (device, key) = open(source, &store);
            let view = device.load(&call, Read::key(key.clone())).unwrap();
            let read = view.observation(&key).unwrap();
            assert!(
                read.fields.contains_key(block),
                "{source}: {:?}",
                read.fields
            );

            let mut tx = device.transaction(None);
            match edit {
                "delete" => tx.delete(&key),
                field => tx.set(&key, &[field], "changed".into()),
            }
            tx.accept_irreversible();
            let mut shown = match tx.load(&call) {
                Ok(()) => String::new(),
                Err(error) => format!("{error} {error:?}"),
            };
            let preview = tx.preview();
            write!(shown, "{preview:?} {} {}", preview.to_json(), tx.stored()).unwrap();
            let committed = match tx.commit(&call) {
                Ok(done) => {
                    write!(shown, "{:?}", done.revert(&call).err()).unwrap();
                    true
                }
                Err(error) => {
                    write!(shown, "{error} {error:?}").unwrap();
                    false
                }
            };
            write!(shown, "{:?}", store.all().unwrap()).unwrap();
            let changes = source != "archive" && ["description", "delete"].contains(&edit);
            assert_eq!(committed, changes, "{source} {edit}: {shown}");
            assert!(!shown.contains(SECRET), "{source} {edit}: {shown}");
        }
    }
}

#[test]
fn an_archive_with_a_fault_never_repeats_its_text() {
    let call = Call::new();
    let good = format!("ltm pool /P/shop {{\n{TEXT}}}\n");
    let cut = good[..good.len() - 40].to_owned();
    let twice = format!("{good}{good}");
    let quote = good.replace("new-secret hunter2", "new-secret \"hunter2");
    for text in [cut, twice, quote, format!("}}{good}"), SECRET.to_owned()] {
        for format in [
            None,
            Some(Format::Scf),
            Some(Format::Ucs),
            Some(Format::Qkview),
        ] {
            let bytes = text.clone().into_bytes();
            let driver = ArchiveDriver::new(Connection::bytes("archive", bytes));
            let driver = Driver::archive(&driver, format, None);
            let error = Adaptor::open([("east", driver)], Providers::in_memory())
                .and_then(|adaptor| adaptor.device("east"))
                .and_then(|device| device.load(&call, Read::kind("ltm/pool")).map(|_| ()));
            let shown = format!("{error:?}");
            assert!(!shown.contains(SECRET), "{format:?}: {shown}");
        }
    }
}
