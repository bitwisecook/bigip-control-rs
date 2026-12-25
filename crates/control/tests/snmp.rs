// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The communities, traps and users of SNMP that a device has. The replies are
//! those of BIG-IP 21.1.0.4, with other values.

use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::{Connection, TmshCarrier, TmshReply, TmshRequest};
use bigip_control::{Call, ObjectRef, Problem};
use bigip_object::Value;
use bigip_transport_fixture::Device as Fixture;
use serde_json::json;

/// tmsh shows the entries only in `/Common`.
#[derive(Clone)]
struct Tmsh {
    device: Fixture,
    lists: Arc<Mutex<Vec<String>>>,
}

const LIST: &str = "cd /Common ; list sys snmp all-properties";

const SHOWN: &str = "sys snmp {
    agent-addresses { tcp6:161 udp6:161 }
    communities {
        one {
            access ro
            community-name <hidden>
            source 192.0.2.1
        }
    }
    disk-monitors {
        root {
            minspace 2000
            path /
        }
    }
    traps {
        out {
            host 192.0.2.2
            port sddp
        }
        plain {
            host 192.0.2.3
        }
    }
    users {
        reader {
            access ro
            username reader
        }
    }
}
";

impl TmshCarrier for Tmsh {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let Some(command) = request.command.as_deref().filter(|c| c.contains("snmp")) else {
            return self.device.run(call, request);
        };
        self.lists.lock().unwrap().push(command.to_owned());
        let stdout = if command == LIST {
            SHOWN.replace("<hidden>", "secret-one")
        } else {
            "sys snmp {\n    agent-addresses { tcp6:161 udp6:161 }\n    communities none\n    \
             disk-monitors none\n    traps none\n    users none\n}\n"
                .into()
        };
        Ok(TmshReply {
            stdout,
            stderr: String::new(),
            exit: Some(0),
        })
    }

    fn protects_input(&self) -> bool {
        true
    }
}

fn rest_reply() -> serde_json::Value {
    let list = |fields: serde_json::Value| {
        let name = fields["fullPath"].clone();
        let mut item = fields;
        item["name"] = name;
        json!({"link": "https://localhost/x", "isSubcollection": true, "items": [item]})
    };
    let mut reply = json!({
        "kind": "tm:sys:snmp:snmpstate",
        "agentAddresses": ["tcp6:161", "udp6:161"],
        "diskMonitors": [{"name": "root", "minspace": 2000, "path": "/"}],
        "communitiesReference": list(json!({"fullPath": "/Common/one", "access": "ro",
            "communityName": "secret-one", "source": "192.0.2.1"})),
        "trapsReference": list(json!({"fullPath": "/Common/out", "host": "192.0.2.2", "port": 1163})),
        "usersReference": list(json!({"fullPath": "/Common/reader", "access": "ro",
            "username": "reader"})),
    });
    let traps = reply["trapsReference"]["items"].as_array_mut().unwrap();
    traps.push(
        json!({"name": "/Common/plain", "fullPath": "/Common/plain", "host": "192.0.2.3", "port": 162}),
    );
    reply
}

fn device(driver: &str) -> (Device, Fixture, Tmsh) {
    let fixture = Fixture::with_pool("/P/shop", &[]).verified();
    fixture.state().replies = [("/mgmt/tm/sys/snmp".to_owned(), rest_reply())].into();
    let tmsh = Tmsh {
        device: fixture.clone(),
        lists: Arc::default(),
    };
    let resolver = |lookup: &bigip_control::secret::SecretLookup| {
        Ok((lookup.location == "new-v1").then(|| "secret-two".to_owned().into()))
    };
    let providers = Providers::in_memory().secrets(Arc::new(resolver));
    let adaptor = if driver == "rest" {
        let rest = RestDriver::new(Connection::exchange(fixture.clone()));
        Adaptor::open([("east-a", rest)], providers)
    } else {
        let driver = TmshDriver::new(Connection::tmsh(tmsh.clone()));
        Adaptor::open([("east-a", driver)], providers)
    };
    (adaptor.unwrap().device("east-a").unwrap(), fixture, tmsh)
}

fn token(name: &str) -> bigip_control::secret::SecretToken {
    bigip_control::secret::SecretToken::new(name).unwrap()
}

fn snmp() -> ObjectRef {
    ObjectRef::new("sys/snmp", "")
}

#[test]
fn the_entries_of_the_device_are_parts() {
    for driver in ["rest", "tmsh"] {
        let (device, _, _) = device(driver);
        let view = device.load(&Call::new(), &[snmp()]).unwrap();
        let seen = view.observation(&snmp()).unwrap();
        let parts = seen.parts.values();
        let mut names: Vec<_> = parts
            .map(|part| (part.key.kind.path(), part.key.name.clone().unwrap()))
            .collect();
        names.sort();
        let wanted = [
            ("communities", "/Common/one"),
            ("traps", "/Common/out"),
            ("traps", "/Common/plain"),
            ("users", "/Common/reader"),
        ];
        let wanted = wanted.map(|(list, name)| (format!("sys/snmp/{list}"), name.into()));
        assert_eq!(names, wanted, "{driver}");
        assert_eq!(seen.blocks["disk-monitors"].len(), 1, "{driver}");
        // tmsh writes the service of a port that has one, and leaves out 162.
        for (name, port) in [("/Common/out", 1163), ("/Common/plain", 162)] {
            let trap = seen
                .parts
                .values()
                .find(|p| p.key.name.as_deref() == Some(name));
            let state = trap.unwrap().field("port");
            assert_eq!(
                state.value(),
                Some(&Value::Integer(port)),
                "{driver} {name}"
            );
        }
    }
}

/// The preview finds the entries, and shows no secret.
#[test]
fn an_entry_of_the_device_can_be_changed_and_deleted() {
    let entry = |list: &str, name: &str| snmp().part(&*format!("sys/snmp/{list}"), name);
    let steps = |driver: &str| match driver {
        "rest" => vec![
            "DELETE /mgmt/tm/sys/snmp/users/~Common~reader;",
            r#"PATCH /mgmt/tm/sys/snmp/communities/~Common~one {"access":"rw","communityName":{"secret":"new-v1"}};"#,
            r#"PATCH /mgmt/tm/sys/snmp/traps/~Common~out {"port":1162};"#,
        ],
        _ => vec![
            "modify sys snmp users delete { /Common/reader };",
            "modify sys snmp communities modify { /Common/one { access rw } };",
            "modify sys snmp traps modify { /Common/out { port 1162 } };",
            "modify sys snmp communities modify { /Common/one { community-name <secret new-v1> } };",
        ],
    };
    for driver in ["rest", "tmsh"] {
        let (device, _, tmsh) = device(driver);
        let one = entry("communities", "/Common/one");
        let mut tx = device.transaction(None);
        tx.set(&one, &["access"], "rw".into());
        tx.secret(&one, &["community-name"], token("new-v1"));
        tx.set(
            &entry("traps", "/Common/out"),
            &["port"],
            Value::Integer(1162),
        );
        tx.delete(&entry("users", "/Common/reader"));
        tx.accept_irreversible();
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        // No lab run of the SDK has given a capability record yet.
        for blocker in &preview.blockers {
            assert_eq!(
                blocker.code, "bigip.qualify.capability",
                "{driver}: {blocker:?}"
            );
        }
        let [unit] = &preview.units[..] else {
            panic!("{driver}: {:?}", preview.units)
        };
        for step in steps(driver) {
            assert!(unit.native.contains(step), "{driver}: {}", unit.native);
        }
        if driver == "tmsh" {
            let lists = tmsh.lists.lock().unwrap();
            assert!(lists.iter().all(|list| list == LIST), "{lists:?}");
        }
        let shown = format!("{} {preview:?}", preview.to_json());
        assert!(!shown.contains("secret-"), "{driver}");
    }
}
