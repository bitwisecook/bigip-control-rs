// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The fixture cases of the equivalence tests, and one device that answers
//! REST, tmsh over shell-REST, and tmsh over SSH from the same case.
//!
//! Each case has a saved configuration, the REST replies, and the output of
//! `cd / ; list <component> <name> all-properties` for each object, in the
//! form that BIG-IP 21.1.0.4 writes it. [`ssh`] serves a case over SSH.

#![allow(dead_code, reason = "each test file uses a part of the support")]

pub mod ssh;

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_call::{Call, Problem};
use bigip_object::ObjectRef;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

/// One configuration in every form.
#[derive(Clone, Debug)]
pub struct Case {
    /// The name, for messages.
    pub name: &'static str,
    /// The saved configuration.
    pub saved: String,
    /// The REST replies by path, with `expandSubcollections=true`.
    pub rest: BTreeMap<String, Json>,
    /// The output of tmsh, by command.
    pub tmsh: BTreeMap<String, String>,
    /// The keys to load, with one that is absent.
    pub keys: Vec<ObjectRef>,
}

impl Case {
    /// The answer of tmsh to one command: the output, the error output and
    /// the exit status.
    pub fn tmsh(&self, command: &str) -> (String, String, u32) {
        if let Some(output) = self.tmsh.get(command) {
            return (output.clone(), String::new(), 0);
        }
        if command.contains("list sys folder /P ") {
            return ("sys folder /P { }\n".into(), String::new(), 0);
        }
        // `cd / ; list ltm pool /P/gone all-properties`
        let words = command.split_whitespace();
        let name = words.rev().find(|word| *word != "all-properties").unwrap();
        let error = format!("01020036:3: The requested object ({name}) was not found.\n");
        (String::new(), error, 1)
    }
}

/// The tmsh command that the tmsh codec sends for a key.
pub fn list(component: &str, name: &str) -> String {
    format!("cd / ; list {component} {name} all-properties")
}

/// The saved form, as BIG-IP writes it. The members are in another order than
/// in REST, a port is a service name, and a ratio is text.
pub const SAVED: &str = r#"ltm node /P/web1 {
    address 10.0.0.1
}
ltm node /P/web2 {
    address 10.0.0.2%2
    description "second node"
    ratio 4
}
ltm pool /P/web {
    load-balancing-mode least-connections-member
    members {
        /P/web2:8443 {
            address 10.0.0.2%2
            ratio 3
        }
        /P/web1:https {
            address 10.0.0.1
            session monitor-enabled
        }
    }
    monitor min 1 of { /Common/http /Common/tcp }
}
ltm rule /P/r {
when HTTP_REQUEST {
    pool /P/web
}
}
ltm virtual /P/vs {
    profiles {
        /Common/tcp { }
    }
    description "the shop"
    destination /P/10.0.0.10:https
    disabled
    ip-protocol tcp
    mask 255.255.255.255
    pool /P/web
    rules {
        /P/r
    }
    source 0.0.0.0/0
    translate-address enabled
    translate-port enabled
    vlans {
        /Common/internal
    }
    vlans-enabled
}
"#;

/// The REST replies for the same objects, with `expandSubcollections=true`.
pub fn replies(monitor: &str) -> BTreeMap<String, Json> {
    let member = |name: &str, address: &str, ratio: i64, session: &str| {
        json!({"kind": "tm:ltm:pool:members:membersstate", "name": name,
               "partition": "P", "fullPath": format!("/P/{name}"), "generation": 9,
               "address": address, "monitor": "default", "priorityGroup": 0,
               "ratio": ratio, "session": session, "state": "checking",
               "connectionLimit": 0, "rateLimit": "disabled"})
    };
    BTreeMap::from([
        (
            "/mgmt/tm/ltm/node/~P~web1".into(),
            json!({"name": "web1", "fullPath": "/P/web1", "generation": 3,
                   "address": "10.0.0.1", "monitor": "default", "ratio": 1,
                   "connectionLimit": 0,
                   "session": "user-enabled", "state": "unchecked"}),
        ),
        (
            "/mgmt/tm/ltm/node/~P~web2".into(),
            json!({"name": "web2", "fullPath": "/P/web2", "generation": 4,
                   "address": "10.0.0.2%2", "description": "second node",
                   "connectionLimit": 0, "monitor": "default", "ratio": 4}),
        ),
        (
            "/mgmt/tm/ltm/pool/~P~web".into(),
            json!({"name": "web", "fullPath": "/P/web", "generation": 8,
                   "loadBalancingMode": "least-connections-member",
                   "monitor": monitor, "allowNat": "yes", "minActiveMembers": 0,
                   "allowSnat": "yes", "queueDepthLimit": 0, "serviceDownAction": "none",
                   "slowRampTime": 10,
                   "membersReference": {"link": "https://localhost/mgmt/tm/ltm/pool/~P~web/members",
                                        "isSubcollection": true,
                                        "items": [member("web1:443", "10.0.0.1", 1, "monitor-enabled"),
                                                  member("web2:8443", "10.0.0.2%2", 3, "user-enabled")]}}),
        ),
        (
            "/mgmt/tm/ltm/rule/~P~r".into(),
            json!({"name": "r", "fullPath": "/P/r", "generation": 2,
                   "apiAnonymous": "when HTTP_REQUEST {\n    pool /P/web\n}"}),
        ),
        (
            "/mgmt/tm/ltm/virtual/~P~vs".into(),
            json!({"name": "vs", "fullPath": "/P/vs", "generation": 10,
                   "description": "the shop", "destination": "/P/10.0.0.10:443",
                   "disabled": true, "ipProtocol": "tcp", "pool": "/P/web",
                   "rules": ["/P/r"], "source": "0.0.0.0/0",
                   "vlans": ["/Common/internal"], "vlansEnabled": true,
                   "addressStatus": "yes", "autoLasthop": "default",
                   "connectionLimit": 0, "mask": "255.255.255.255", "sourcePort": "preserve",
                   "translateAddress": "enabled", "translatePort": "enabled",
                   "sourceAddressTranslation": {"type": "none"},
                   "profilesReference": {"link": "https://localhost/mgmt/tm/ltm/virtual/~P~vs/profiles",
                                         "isSubcollection": true,
                                         "items": [{"name": "tcp", "partition": "Common",
                                                    "fullPath": "/Common/tcp", "context": "all"}]},
                   "policiesReference": {"link": "https://localhost/mgmt/tm/ltm/virtual/~P~vs/policies",
                                         "isSubcollection": true}}),
        ),
    ])
}

/// The monitor rule of the pool, as REST writes it.
pub const MONITOR: &str = "min 1 of { /Common/http /Common/tcp } ";

/// The output of tmsh for the five kinds, after `cd /`. tmsh writes each name
/// relative to `/`, a well-known port as its service, `none` for a text field
/// without a value, and the properties of a rule before its code.
const TMSH: [(&str, &str, &str); 5] = [
    (
        "ltm node",
        "/P/web1",
        "ltm node P/web1 {
    address 10.0.0.1
    app-service none
    connection-limit 0
    description none
    dynamic-ratio 1
    ephemeral false
    fqdn {
        address-family ipv4
        autopopulate disabled
        name none
    }
    logging disabled
    metadata none
    monitor default
    partition P
    rate-limit disabled
    ratio 1
    session user-enabled
    state unchecked
}
",
    ),
    (
        "ltm node",
        "/P/web2",
        "ltm node P/web2 {
    address 10.0.0.2%2
    app-service none
    connection-limit 0
    description \"second node\"
    dynamic-ratio 1
    ephemeral false
    fqdn {
        address-family ipv4
        autopopulate disabled
        name none
    }
    logging disabled
    metadata none
    monitor default
    partition P
    rate-limit disabled
    ratio 4
    session user-enabled
    state unchecked
}
",
    ),
    (
        "ltm pool",
        "/P/web",
        "ltm pool P/web {
    allow-nat yes
    allow-snat yes
    app-service none
    description none
    load-balancing-mode least-connections-member
    members {
        P/web1:https {
            address 10.0.0.1
            app-service none
            connection-limit 0
            description none
            fqdn {
                autopopulate disabled
                name none
            }
            metadata none
            monitor default
            priority-group 0
            profiles none
            ratio 1
            session monitor-enabled
            state checking
        }
        P/web2:pcsync-https {
            address 10.0.0.2%2
            app-service none
            connection-limit 0
            description none
            fqdn {
                autopopulate disabled
                name none
            }
            metadata none
            monitor default
            priority-group 0
            profiles none
            ratio 3
            session user-enabled
            state checking
        }
    }
    metadata none
    min-active-members 0
    monitor min 1 of { Common/http Common/tcp }
    partition P
    queue-depth-limit 0
    service-down-action none
    slow-ramp-time 10
}
",
    ),
    (
        "ltm rule",
        "/P/r",
        "ltm rule P/r {
    app-service none
    partition P
when HTTP_REQUEST {
    pool /P/web
}
}
",
    ),
    (
        "ltm virtual",
        "/P/vs",
        "ltm virtual P/vs {
    address-status yes
    app-service none
    auth none
    auto-lasthop default
    connection-limit 0
    creation-time 2026-12-17:13:53:39
    description \"the shop\"
    destination P/10.0.0.10:https
    disabled
    ip-protocol tcp
    last-modified-time 2026-12-17:13:53:39
    mask 255.255.255.255
    partition P
    persist none
    policies none
    pool P/web
    profiles {
        Common/tcp {
            context all
        }
    }
    rules {
        P/r
    }
    source 0.0.0.0/0
    source-address-translation {
        pool none
        type none
    }
    source-port preserve
    traffic-matching-criteria none
    translate-address enabled
    translate-port enabled
    vlans {
        Common/internal
    }
    vlans-enabled
    vs-index 6
}
",
    ),
];

/// The five current kinds, with a pool that is not there.
pub fn five_kinds() -> Case {
    Case {
        name: "five kinds",
        saved: SAVED.into(),
        rest: replies(MONITOR),
        tmsh: TMSH
            .iter()
            .map(|(component, name, output)| (list(component, name), (*output).to_owned()))
            .collect(),
        keys: [
            ("ltm/virtual", "/P/vs"),
            ("ltm/pool", "/P/web"),
            ("ltm/node", "/P/web1"),
            ("ltm/node", "/P/web2"),
            ("ltm/rule", "/P/r"),
            ("ltm/pool", "/P/gone"),
        ]
        .map(|(kind, name)| ObjectRef::new(kind, name))
        .into(),
    }
}

/// A kind that only the captured layer of the catalogue describes: its fields
/// come from the REST tables.
pub fn generic() -> Case {
    let saved = "net vlan /Common/external {
    description uplink
    if-index 160
    interfaces {
        1.1 {
            tagged
        }
    }
    mtu 9000
    syn-flood-rate-limit 2000
    syncache-threshold 32000
    tag 4094
}
";
    let tmsh = "net vlan Common/external {
    app-service none
    auto-lasthop default
    cmp-hash default
    customer-tag none
    dag-round-robin disabled
    dag-tunnel outer
    description uplink
    failsafe disabled
    failsafe-action failover-restart-tm
    failsafe-timeout 90
    fwd-mode l3
    hardware-syncookie disabled
    if-index 160
    interfaces {
        1.1 {
            app-service none
            tag-mode none
            tagged
        }
    }
    learning enable-forward
    mtu 9000
    partition Common
    sflow {
        poll-interval 0
        poll-interval-global yes
        sampling-rate 0
        sampling-rate-global yes
    }
    source-checking disabled
    syn-flood-rate-limit 2000
    syncache-threshold 32000
    tag 4094
}
";
    let reply = json!({"kind": "tm:net:vlan:vlanstate", "name": "external",
        "partition": "Common", "fullPath": "/Common/external", "generation": 7,
        "autoLasthop": "default", "cmpHash": "default", "dagRoundRobin": "disabled",
        "dagTunnel": "outer", "description": "uplink", "failsafe": "disabled",
        "failsafeAction": "failover-restart-tm", "failsafeTimeout": 90,
        "fwdMode": "l3", "hardwareSyncookie": "disabled", "ifIndex": 160,
        "interfacesReference": {"isSubcollection": true, "items": [
            {"kind": "tm:net:vlan:interfaces:interfacesstate", "name": "1.1",
             "fullPath": "1.1", "generation": 7, "tagMode": "none", "tagged": true},
        ]},
        "learning": "enable-forward", "mtu": 9000, "sflow": {"pollInterval": 0,
        "pollIntervalGlobal": "yes", "samplingRate": 0, "samplingRateGlobal": "yes"},
        "sourceChecking": "disabled", "synFloodRateLimit": 2000,
        "syncacheThreshold": 32000, "tag": 4094});
    Case {
        name: "generic",
        saved: saved.into(),
        rest: BTreeMap::from([("/mgmt/tm/net/vlan/~Common~external".into(), reply)]),
        tmsh: BTreeMap::from([(list("net vlan", "/Common/external"), tmsh.into())]),
        keys: vec![
            ObjectRef::new("net/vlan", "/Common/external"),
            ObjectRef::new("net/vlan", "/Common/gone"),
        ],
    }
}

/// Every case.
pub fn cases() -> Vec<Case> {
    vec![five_kinds(), generic()]
}

/// A device that answers from one case: GET from the REST replies, and the
/// bash utility with the answers of tmsh.
#[derive(Clone)]
pub struct Device(pub Arc<Case>);

impl HttpExchange for Device {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let (status, body) = match (request.method.as_str(), path) {
            ("GET", "/mgmt/tm/sys/folder/~P") => (200, json!({"fullPath": "/P"})),
            ("GET", path) => match self.0.rest.get(path) {
                Some(reply) => (200, reply.clone()),
                None => (
                    404,
                    json!({"code": 404, "message": "The requested object was not found."}),
                ),
            },
            ("POST", "/mgmt/tm/util/bash") => (200, self.bash(&request.body)),
            _ => (404, json!({"code": 404, "message": "not found"})),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

impl Device {
    /// Runs the script of shell over REST: `( tmsh -q -c '…' ) 2>&1` and the
    /// status line.
    fn bash(&self, body: &[u8]) -> Json {
        let body: Json = serde_json::from_slice(body).unwrap();
        let arguments = body["utilCmdArgs"].as_str().unwrap();
        let script = arguments
            .strip_prefix("-c \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap()
            .replace(r#"\""#, "\"")
            .replace(r"\\", "\\");
        let inner = script
            .strip_prefix("( ")
            .and_then(|rest| rest.split_once(" ) 2>&1;"))
            .map(|(inner, _)| inner)
            .unwrap();
        let command = unquote(inner.strip_prefix("tmsh -q -c ").unwrap());
        let (output, error, status) = self.0.tmsh(&command);
        json!({"kind": "tm:util:bash:runstate", "command": "run",
               "commandResult": format!("{output}{error}\n__bigip_shell_status={status}\n")})
    }
}

/// The word of a shell in single quotes.
pub fn unquote(word: &str) -> String {
    word.strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap()
        .replace(r"'\''", "'")
}
