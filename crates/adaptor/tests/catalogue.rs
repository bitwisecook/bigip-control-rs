// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The compiled catalogue: every part in one file, and `load` for every
//! catalogued kind.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::{
    Bound, Read, appliance::Capability, catalogue, codec::archive::ArchiveCodec,
    codec::rest::RestCodec, load, schema,
};
use bigip_call::{Call, Problem};
use bigip_object::catalogue::{Catalogue, Part};
use bigip_object::{FieldState, Form, Kind, ObjectRef, Origin, UnreadReason, Value};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};

#[path = "../examples/managed_fields.rs"]
mod managed_fields;

#[test]
fn the_list_of_managed_fields_tells_what_a_change_can_do() {
    let list = managed_fields::list();
    let field = |kind: &str, field: &str| &list["kinds"][kind]["fields"][field];
    for (kind, name, write) in [
        ("ltm/pool", "description", "change"),
        ("ltm/rule", "code", "change"),
        ("ltm/node", "address", "create"),
        ("ltm/node", "fqdn", "create"),
        ("ltm/node", "fqdn-interval", "change"),
        ("ltm/profile/client-ssl/cert-key-chain", "cert", "change"),
        ("sys/file/ssl-cert", "subject", "none"),
    ] {
        assert_eq!(field(kind, name)["write"], write, "{kind} {name}");
    }
    assert_eq!(field("ltm/pool", "no-such-option"), &Json::Null);
    assert_eq!(field("ltm/node", "monitor")["default"], "default");
    assert_eq!(list["kinds"]["ltm/pool"]["reviewed"], true);

    // REST can only show a report, and can only make and delete a certificate request.
    let kinds = list["kinds"].as_object().unwrap();
    for kind in [
        "analytics/asm-cpu/report",
        "ltm/persistence/persist-records",
        "cli/version",
        "sys/clock",
        "sys/connection",
        "sys/console",
        "sys/disk/directory",
        "sys/fix-connection",
    ] {
        assert!(!kinds.contains_key(kind), "{kind}");
    }
    assert!(kinds.contains_key("analytics/asm-cpu/scheduled-report"));
    assert_eq!(field("sys/crypto/csr", "common-name")["write"], "create");
    for capability in bigip_adaptor::appliance::capabilities() {
        let kind = capability.kind;
        let fields = schema()
            .kinds()
            .any(|k| k.kind.path() == kind && !k.fields.is_empty());
        // An engine writes these, and not a plan of fields.
        let by_engine = [
            "cm/device-group/step",
            "cm/device-trust",
            "cm/traffic-group/step",
            "sys/application/service",
            "sys/extension-packages",
            "sys/failover/step",
            "sys/iapps-lx-block",
            "sys/management-network",
            "sys/network-object",
            "sys/provision",
            "sys/software-install",
        ];
        // A nested block is a value of its object.
        let is_block = capability.operation == "set-block-field";
        let fields = fields && !is_block && !by_engine.contains(&&*kind);
        assert!(!fields || kinds.contains_key(&kind), "{kind}");
    }

    // Each field of the list is one that a plan knows, and the reverse.
    for kind in schema().kinds() {
        let path = kind.kind.path();
        let Some(listed) = list["kinds"][&path]["fields"].as_object() else {
            continue;
        };
        let known = kind.fields.len() + usize::from(kind.code.is_some());
        assert_eq!(listed.len(), known, "{path}");
    }
}

#[test]
fn every_input_is_in_one_file_with_its_origin_and_scope() {
    let compiled = catalogue();
    let text = compiled.to_text();
    assert_eq!(Catalogue::parse(&text).unwrap().digest(), compiled.digest());
    let sources: Vec<_> = compiled.sources().into_iter().map(|s| s.name).collect();
    for input in [
        "ltm.toml",
        "tmsh-v17-topics.tsv",
        "v21-routes.json",
        "rest-property-metadata.json.gz",
        "ltm-virtual-fields.toml",
        "capabilities.toml",
        "ltm-adaptor.toml",
    ] {
        assert!(sources.iter().any(|s| &**s == input), "{input}");
    }
    // A public build has only public inputs; a private build adds its
    // private packs.
    let private = option_env!("BIGIP_PRIVATE_CATALOGUE").is_some();
    assert!(
        compiled
            .sources()
            .iter()
            .all(|s| &*s.scope == "public" || (private && &*s.scope == "private"))
    );
    // The REST routes and the tmsh topics are in it.
    assert!(compiled.records_of(Part::Rest, "route").count() > 5000);
    // The iRule pages of the tmsh manual are topics, not kinds.
    assert!(compiled.records_of(Part::Tmsh, "kind").count() > 1000);
    assert!(compiled.records_of(Part::Tmsh, "topic").count() > 1000);
    // So is the summary of each field of the virtual server.
    let server = compiled.kind("ltm/virtual").unwrap();
    let limit = server
        .fields
        .iter()
        .find(|f| &*f.name == "connection-limit");
    assert!(limit.is_some_and(|f| f.summary.is_some()));
    let pool = server
        .fields
        .iter()
        .find(|f| &*f.name == "default-pool")
        .unwrap();
    assert!(
        pool.summary.is_some(),
        "the summary of `pool` joins `default-pool`"
    );
}

#[test]
fn the_approved_writes_are_capability_records() {
    let records = catalogue().capabilities();
    let declared: Vec<_> = records
        .iter()
        .filter(|c| &*c.driver == "declared")
        .collect();
    assert_eq!(declared.len(), 3);
    for record in declared {
        assert_eq!(
            (&*record.version, record.build.as_deref()),
            ("21.1.0.4", Some("0.0.3")),
            "Declarative API writes are approved for one build"
        );
        assert_eq!(
            record.route.as_deref(),
            Some(bigip_adaptor::codec::declared::ROUTE)
        );
    }
    let routes = bigip_adaptor::appliance::capabilities();
    // Each operation of a pool has a record for each route that a lab run
    // proved: the member write, the part write and the object write of REST, and
    // the cli transaction of tmsh.
    let has = |operation: &str, route: &str| {
        routes
            .iter()
            .any(|c| c.kind == "ltm/pool" && c.operation == operation && c.route == route)
    };
    for operation in ["set-member-field", "clear-member-field"] {
        assert!(has(operation, bigip_adaptor::codec::rest::MEMBER_ROUTE));
        assert!(has(operation, bigip_adaptor::codec::tmsh::ROUTE));
        // It resets the fields that it leaves out.
        assert!(!has(operation, bigip_adaptor::codec::rest::ROUTE));
    }
    for operation in ["add-part", "remove-part"] {
        assert!(has(operation, bigip_adaptor::codec::rest::PART_ROUTE));
        assert!(has(operation, bigip_adaptor::codec::tmsh::ROUTE));
    }
    for operation in ["create", "delete", "set-field", "clear-field"] {
        assert!(has(operation, bigip_adaptor::codec::rest::OBJECT_ROUTE));
        assert!(has(operation, bigip_adaptor::codec::tmsh::ROUTE));
    }
    // The apply cycles: the draft and the publish of an LTM policy, through
    // each driver, and the apply of an access profile through tmsh.
    let cycle = |kind: &str, operation: &str, route: &str| {
        routes
            .iter()
            .any(|c| c.kind == kind && c.operation == operation && c.route == route)
    };
    for operation in ["create-draft", "publish"] {
        assert!(cycle(
            "ltm/policy",
            operation,
            bigip_adaptor::codec::rest::OBJECT_ROUTE
        ));
        assert!(cycle(
            "ltm/policy",
            operation,
            bigip_adaptor::codec::tmsh::ROUTE
        ));
    }
    assert!(cycle(
        "apm/profile/access",
        "apply",
        bigip_adaptor::codec::tmsh::ROUTE
    ));
    // Every change to a WAF policy, and its apply, in one bulk task.
    for operation in [
        "set-field",
        "add-part",
        "remove-part",
        "set-member-field",
        "apply",
    ] {
        assert!(cycle(
            "asm/policy",
            operation,
            bigip_adaptor::codec::asm::ROUTE
        ));
    }
    // A staged copy of a WAF policy.
    assert!(cycle(
        "asm/policy",
        "copy",
        bigip_adaptor::copy::WAF_COPY_ROUTE
    ));
    // A staged copy of an access profile, through REST.
    assert!(cycle(
        "apm/profile/access",
        "copy",
        bigip_adaptor::copy::access::ACCESS_COPY_ROUTE
    ));
    // The traffic switch of a serving path on the DNS module.
    assert!(cycle(
        "gtm/pool/a",
        "set-field",
        bigip_adaptor::codec::rest::OBJECT_ROUTE
    ));
    assert_eq!(routes.len(), 245);
    // The attach of a WAF policy changes the profiles of a virtual server.
    let effects = catalogue().switch_effects();
    assert!(effects.iter().any(|e| &*e.kind == "asm/policy"
        && e.on.as_deref() == Some("ltm/virtual")
        && e.adds.as_deref() == Some("security/bot-defense/asm-profile")));
    assert!(routes.iter().all(|c| c.version == "21.1.0.4"));
}

#[test]
fn the_objects_of_a_native_application_come_and_go_over_both_drivers() {
    let routes = bigip_adaptor::appliance::capabilities();
    for kind in [
        "ltm/virtual",
        "ltm/monitor/http",
        "ltm/monitor/tcp",
        "ltm/node",
        "ltm/rule",
        "ltm/profile/http",
        "ltm/profile/client-ssl",
    ] {
        for operation in ["create", "delete"] {
            let mut found: Vec<_> = routes
                .iter()
                .filter(|c| c.kind == kind && c.operation == operation)
                .map(|c| &*c.route)
                .collect();
            found.sort_unstable();
            let tmsh = match (kind, operation) {
                ("ltm/rule", "create") => bigip_adaptor::codec::tmsh::MERGE_ROUTE,
                _ => bigip_adaptor::codec::tmsh::ROUTE,
            };
            assert_eq!(
                found,
                [bigip_adaptor::codec::rest::OBJECT_ROUTE, tmsh],
                "{operation} of {kind}"
            );
        }
    }
}

/// The operations of a kind that have a record for a route, in order.
fn recorded(kind: &str, route: &str) -> Vec<String> {
    let routes = bigip_adaptor::appliance::capabilities();
    let mut found: Vec<_> = routes
        .into_iter()
        .filter(|c| c.kind == kind && c.route == route)
        .map(|c| c.operation.clone())
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn a_kind_has_only_the_operations_that_a_run_of_the_hosts_showed() {
    let route = bigip_adaptor::codec::rest::OBJECT_ROUTE;
    for kind in ["net/tunnels/tunnel", "gtm/rule"] {
        assert_eq!(
            recorded(kind, route),
            ["create", "delete", "set-field"],
            "{kind}"
        );
    }
    assert_eq!(
        recorded("ltm/profile/server-ssl", route),
        ["clear-field", "create", "delete", "set-field"]
    );
    assert_eq!(recorded("apm/policy/access-policy", route), ["set-field"]);
}

#[test]
fn a_write_without_a_whole_lab_run_has_no_record() {
    let (object, part) = ("route:rest-object:1", "route:rest-part:1");
    let (replace, tmsh) = ("route:rest-replace:1", "route:tmsh-transaction:1");
    let whole = ["clear-field", "create", "delete", "set-field"];
    let come_and_go = ["create", "delete"];
    let made = ["create", "delete", "set-field"];
    let merge = "route:tmsh-merge:1";
    let expected: [(&str, &str, &[&str]); 23] = [
        ("ltm/cipher/rule", object, &whole),
        ("ltm/cipher/rule", tmsh, &made),
        ("ltm/cipher/group", object, &whole),
        ("ltm/cipher/group", tmsh, &made),
        ("cli/script", object, &come_and_go),
        ("cli/script", replace, &["clear-field", "set-field"]),
        ("cli/script", merge, &["create"]),
        ("cli/script", tmsh, &["delete", "set-field"]),
        ("ltm/data-group/internal", object, &come_and_go),
        ("gtm/pool/a", object, &["set-field"]),
        ("gtm/wideip/a", object, &[]),
        ("gtm/wideip/a", tmsh, &[]),
        ("gtm/server", object, &[]),
        ("security/firewall/policy", object, &[]),
        (
            "ltm/profile/client-ssl",
            part,
            &["add-part", "remove-part", "set-member-field"],
        ),
        (
            "ltm/profile/client-ssl",
            tmsh,
            &[
                "add-part",
                "create",
                "delete",
                "remove-part",
                "set-field",
                "set-member-field",
            ],
        ),
        ("ltm/profile/server-ssl", tmsh, &whole),
        ("ltm/node", tmsh, &made),
        ("auth/radius-server", object, &["set-field"]),
        ("auth/radius-server", tmsh, &["set-field"]),
        ("ltm/monitor/radius", object, &["set-field"]),
        ("ltm/monitor/radius", tmsh, &["set-field"]),
        ("sys/file/ssl-cert", object, &[]),
    ];
    for (kind, route, operations) in expected {
        assert_eq!(recorded(kind, route), operations, "{kind} over {route}");
    }
    let entries = [
        "add-part",
        "clear-member-field",
        "remove-part",
        "set-member-field",
    ];
    assert_eq!(recorded("ltm/data-group/internal", part), entries);
    let mut both = [&entries[..], &come_and_go].concat();
    both.sort_unstable();
    assert_eq!(recorded("ltm/data-group/internal", tmsh), both);
}

/// The deployments through AS3 that have a record, and no record of the change or
/// the removal that must come after them on the same build.
fn deployments_without_a_way_back(records: &[Capability]) -> Vec<String> {
    let as3: Vec<_> = records
        .iter()
        .filter(|one| one.route == "route:rest-as3-tenant:1")
        .collect();
    let has = |deployed: &Capability, operation: String| {
        as3.iter().any(|one| {
            one.operation == operation
                && one.kind == deployed.kind
                && one.version == deployed.version
                && one.build == deployed.build
        })
    };
    as3.iter()
        .filter_map(|one| {
            let (action, version) = one.operation.split_once('@')?;
            let complete = one.build.is_some()
                && has(one, format!("restore@{version}"))
                && has(one, format!("remove@{version}"));
            (action.starts_with("deploy") && !complete).then(|| one.operation.clone())
        })
        .collect()
}

#[test]
fn as3_deploys_only_where_it_can_also_change_and_remove() {
    let record = |operation: &str, build: Option<&str>| Capability {
        kind: "sys/as3-tenant".into(),
        operation: operation.into(),
        route: "route:rest-as3-tenant:1".into(),
        version: "21.1.0.4".into(),
        build: build.map(Into::into),
    };
    let on = |operation| record(operation, Some("0.0.3"));
    let whole = [
        on("deploy@3.56.0-10"),
        on("deploy-application@3.56.0-10"),
        on("restore@3.56.0-10"),
        on("remove@3.56.0-10"),
    ];
    assert_eq!(deployments_without_a_way_back(&whole), [""; 0]);
    assert_eq!(deployments_without_a_way_back(&whole[..3]).len(), 2);
    for other in [
        on("remove@3.55.0-1"),
        record("remove@3.56.0-10", Some("0.0.4")),
        record("remove@3.56.0-10", None),
    ] {
        let mut records = whole.to_vec();
        records[3] = other;
        assert_eq!(deployments_without_a_way_back(&records).len(), 2);
    }
    let every_build = whole.clone().map(|one| Capability { build: None, ..one });
    assert_eq!(deployments_without_a_way_back(&every_build).len(), 2);

    let records = bigip_adaptor::appliance::capabilities();
    assert_eq!(deployments_without_a_way_back(&records), [""; 0]);
}

#[test]
fn an_onboarding_engine_is_recorded_for_one_build() {
    let entries = ["add-part", "remove-part", "set-member-field"];
    let states = [
        "activate",
        "create",
        "deactivate",
        "delete",
        "update-inputs",
    ];
    let expected: [(&str, &str, &[&str]); 15] = [
        (
            "sys/management-network",
            "route:tmsh-management-network:1",
            &["configure-dns", "configure-ntp"],
        ),
        ("sys/provision", "route:tmsh-provision:1", &["set-field"]),
        (
            "sys/extension-packages",
            "route:rest-extension-package:1",
            &["install", "uninstall", "upgrade"],
        ),
        (
            "sys/application/service",
            "route:rest-iapp-service:1",
            &["create", "delete", "reconfigure"],
        ),
        ("sys/iapps-lx-block", "route:rest-iapps-lx-block:1", &states),
        ("gtm/server", "route:rest-part:1", &entries),
        ("gtm/pool/a", "route:rest-part:1", &entries),
        ("gtm/wideip/a", "route:rest-part:1", &entries),
        ("cm/device-group", "route:tmsh-config-sync:1", &["sync"]),
        (
            "sys/software-install",
            "route:tmsh-software-install:1",
            &["install"],
        ),
        (
            "sys/network-object",
            "route:tmsh-network-object:1",
            &["ensure-route", "ensure-self", "ensure-vlan"],
        ),
        (
            "cm/device-group/step",
            "route:tmsh-device-group:1",
            &["ensure-group", "remove-group"],
        ),
        (
            "cm/traffic-group/step",
            "route:tmsh-traffic-group:1",
            &["ensure-traffic-group", "remove-traffic-group"],
        ),
        (
            "cm/device-trust",
            "route:tmsh-device-trust:1",
            &["add-peer"],
        ),
        ("sys/failover/step", "route:tmsh-failover:1", &["standby"]),
    ];
    let routes = bigip_adaptor::appliance::capabilities();
    for (kind, route, operations) in expected {
        assert_eq!(recorded(kind, route), operations, "{kind}");
        let mut of_kind = routes.iter().filter(|c| c.kind == kind && c.route == route);
        assert!(
            of_kind.all(|c| c.build.as_deref() == Some("0.0.3")),
            "{kind}"
        );
    }
}

#[test]
fn zonerunner_writes_have_their_own_routes() {
    let routes = bigip_adaptor::appliance::capabilities();
    let cycle = |kind: &str, operation: &str, route: &str| {
        routes
            .iter()
            .any(|c| c.kind == kind && c.operation == operation && c.route == route)
    };
    // `ZoneRunner`: record sets as a dynamic update, and views, zones and
    // options as an edit of the configuration file of the name server.
    for operation in ["create", "delete", "set-field"] {
        assert!(cycle(
            "zonerunner/record",
            operation,
            bigip_adaptor::codec::zonerunner::UPDATE_ROUTE
        ));
    }
    for kind in ["zonerunner/view", "zonerunner/zone"] {
        for operation in ["create", "delete", "set-field", "clear-field"] {
            assert!(cycle(
                kind,
                operation,
                bigip_adaptor::codec::zonerunner::CONFIG_ROUTE
            ));
        }
    }
    assert!(cycle(
        "zonerunner/options",
        "set-field",
        bigip_adaptor::codec::zonerunner::CONFIG_ROUTE
    ));
    assert!(
        routes
            .iter()
            .filter(|c| c.kind.starts_with("zonerunner/"))
            .all(|c| c.version == "21.1.0.4")
    );
}

#[test]
fn every_item_that_the_gui_writes_has_a_carrier() {
    let compiled = catalogue();
    let routes = bigip_adaptor::appliance::capabilities();
    // The GUI part: each item is a kind of the model, with a form for each
    // operation through the route of the GUI, for one build.
    let items = bigip_adaptor::codec::tmui::items();
    assert_ne!(items.len(), 0, "the GUI part has items");
    for item in items {
        let kind = item.kind.path();
        assert!(
            compiled
                .records_of(Part::Model, "kind")
                .any(|r| *r.id == *kind),
            "{kind}"
        );
        for operation in ["create", "delete", "set-field", "clear-field"] {
            assert!(
                routes.iter().any(|c| c.kind == kind
                    && c.operation == operation
                    && c.route == bigip_adaptor::codec::tmui::ROUTE
                    && c.version == "21.1.0.4"),
                "{kind}#{operation}"
            );
        }
        assert!(!item.fields.is_empty(), "{kind}");
        let record = compiled
            .records_of(Part::Tmui, "item")
            .find(|r| *r.id == *kind)
            .expect("the record");
        assert_eq!(record.get("build"), Some("21.1.0.4"), "{kind}");
    }
    // Nothing else goes through the route of the GUI.
    for capability in routes
        .iter()
        .filter(|c| c.route == bigip_adaptor::codec::tmui::ROUTE)
    {
        assert!(
            bigip_adaptor::codec::tmui::is_tmui(&Kind::new(&capability.kind)),
            "{}",
            capability.kind
        );
    }
    // The static study of the GUI code is a private pack: each item that the
    // GUI writes has a carrier, or the lab proved that nothing writes it.
    let study: Vec<_> = compiled.records_of(Part::Tmui, "study").collect();
    assert_eq!(
        study.is_empty(),
        option_env!("BIGIP_PRIVATE_CATALOGUE").is_none(),
        "study records only in a private build"
    );
    for record in study {
        match record.get("category") {
            Some("tmui") => {
                let kind = record.get("kind").unwrap_or_default();
                assert!(
                    bigip_adaptor::codec::tmui::is_tmui(&Kind::new(kind)),
                    "{}: {kind} is not in the GUI part",
                    record.id
                );
            }
            Some("property" | "status" | "base" | "refused" | "unwritable") => {}
            other => panic!("{}: no carrier ({other:?})", record.id),
        }
    }
}

#[test]
fn the_model_part_gives_replacement_device_and_version_facts() {
    let compiled = catalogue();
    let member = compiled.kind("ltm/pool/members").unwrap();
    assert_eq!(member.version, 1);
    assert_eq!(member.part_of.as_deref(), Some("ltm/pool"));
    let address = member
        .fields
        .iter()
        .find(|f| &*f.name == "address")
        .unwrap();
    assert!(address.replace_only);
    // A field that the device sets, from the REST tables. The schema of a
    // reviewed kind has it only if its record says so.
    for (kind, reviewed) in [("ltm/virtual", true), ("net/route-domain", false)] {
        let owner = compiled.kind(kind).unwrap();
        let mut fields = owner.fields.iter();
        let active = fields.find(|f| &*f.name == "fw-active").unwrap();
        assert!(active.device && active.reviewed == reviewed, "{kind}");
    }
    assert!(!compiled.kind("net/vlan").unwrap().reviewed);
}

#[test]
fn the_codecs_of_the_five_kinds_take_their_names_from_the_maps() {
    let schema = schema();
    let server = schema.get(&Kind::new("ltm/virtual")).unwrap();
    let pool = server.get("default-pool").unwrap();
    assert_eq!((&*pool.tmsh, &*pool.rest), ("pool", "pool"));
    assert_eq!(&*server.get("vlans-enabled").unwrap().rest, "vlansEnabled");
    let member = schema.get(&Kind::new("ltm/pool/members")).unwrap();
    assert_eq!(
        member.get("session").unwrap().omitted.as_deref(),
        Some("user-enabled")
    );
    assert_eq!(
        schema.get(&Kind::new("ltm/rule")).unwrap().code.as_deref(),
        Some("apiAnonymous")
    );
    // A reviewed kind has only its reviewed fields.
    assert!(server.get("throughput-capacity").is_none());
}

/// A device that answers GET from a table of replies.
struct Replies(BTreeMap<String, Json>);

impl HttpExchange for Replies {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let (status, body) = match self.0.get(path) {
            Some(reply) => (200, reply.clone()),
            None => (404, json!({"code": 404, "message": "not found"})),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

#[test]
fn load_accepts_every_catalogued_kind_and_a_generic_object_shows_its_fields() {
    // Every kind of object in the catalogue has a schema, so `load` reads it.
    let schema = schema();
    let kinds = catalogue().kinds();
    let objects = kinds.iter().filter(|k| !k.id.ends_with('*'));
    for kind in objects {
        assert!(schema.get(&Kind::new(&kind.id)).is_some(), "{}", kind.id);
    }
    let vlan = json!({"kind": "tm:net:vlan:vlanstate", "name": "external",
        "partition": "Common", "fullPath": "/Common/external", "generation": 7,
        "mtu": 9000, "tag": 4094, "sourceChecking": "disabled",
        "description": "uplink"});
    let device = Replies(BTreeMap::from([(
        "/mgmt/tm/net/vlan/~Common~external".to_owned(),
        vlan,
    )]));
    let codec = Bound::Codec(Arc::new(RestCodec::new(device)));
    let key = ObjectRef::new("net/vlan", "/Common/external");
    let view = load(&Call::default(), "east-a", &codec, &Read::key(key.clone())).unwrap();
    let vlan = view.get(&key).unwrap();
    assert_eq!(vlan.field("mtu").value(), Some(&Value::Integer(9000)));
    assert_eq!(
        vlan.field("description").value(),
        Some(&Value::Text("uplink".into()))
    );
    // A field that the reply leaves out has the default of the REST tables.
    assert!(matches!(
        vlan.field("failsafe-timeout"),
        FieldState::Known {
            value: Value::Integer(90),
            origin: Origin::Default { .. }
        }
    ));
    let known = schema.get(&Kind::new("net/vlan")).unwrap();
    let interfaces = Form::Parts(Kind::new("net/vlan/interfaces"));
    assert_eq!(known.get("interfaces").unwrap().form, interfaces);
}

#[test]
fn an_archive_and_rest_give_the_same_generic_object() {
    let saved =
        "net vlan /Common/external {\n    description uplink\n    mtu 9000\n    tag 4094\n}\n";
    let bytes = Arc::new(Bytes::new("bigip.conf", saved.as_bytes().to_vec()));
    let archive = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let reply = json!({"kind": "tm:net:vlan:vlanstate", "name": "external",
        "partition": "Common", "fullPath": "/Common/external", "generation": 7,
        "description": "uplink", "mtu": 9000, "tag": 4094});
    let rest = Bound::Codec(Arc::new(RestCodec::new(Replies(BTreeMap::from([(
        "/mgmt/tm/net/vlan/~Common~external".to_owned(),
        reply,
    )])))));
    let key = ObjectRef::new("net/vlan", "/Common/external");
    let keys = std::slice::from_ref(&key);
    let from_archive = load(&Call::default(), "east-a", &archive, &Read::from(keys)).unwrap();
    let from_rest = load(&Call::default(), "east-a", &rest, &Read::from(keys)).unwrap();
    assert_eq!(
        from_archive.get(&key).unwrap().field("tag").value(),
        Some(&Value::Integer(4094))
    );
    let given = from_archive.observation(&key).unwrap();
    assert!(given.fields.len() > 10);
    for (name, state) in &given.fields {
        let rest = from_rest.observation(&key).unwrap().field(name);
        assert!(rest.same_value(state), "{name}: {state:?}, {rest:?}");
    }
    // No public document gives the default, so the text proves nothing.
    assert!(matches!(
        given.field("fwd-mode"),
        FieldState::Unread(UnreadReason::NotRequested)
    ));
}

#[test]
fn a_type_that_the_lab_proves_adds_to_the_captured_fields() {
    let (catalogue, schema) = (catalogue(), schema());
    let has_kind = |kind: &str| {
        let family = kind.strip_suffix('*');
        let mut kinds = catalogue.records_of(Part::Model, "kind");
        kinds.any(|known| family.map_or(*known.id == *kind, |family| known.id.starts_with(family)))
    };
    let mut unstated = 0;
    for record in ["field", "member"] {
        for field in catalogue.records_of(Part::Model, record) {
            let targets = field.get("to").unwrap_or_default().split_terminator(',');
            let missing: Vec<_> = targets.filter(|kind| !has_kind(kind)).collect();
            if record == "member" || field.get("unstated").is_some() {
                assert!(missing.is_empty(), "{}: {missing:?}", field.id);
            }
            if field.get("unstated").is_none() {
                continue;
            }
            unstated += 1;
            let (kind, name) = field.id.split_once('#').unwrap();
            // A type alone does not make a kind a reviewed one, which would hide
            // its captured fields.
            let mut fields = catalogue.records_of(Part::Model, "field");
            let by_hand = fields.any(|other| {
                other.id.split_once('#').unwrap().0 == kind
                    && other.get("reviewed").is_some()
                    && other.get("unstated").is_none()
            });
            assert!(field.get("reviewed").is_none() || by_hand, "{}", field.id);
            let known = schema.get(&Kind::new(kind)).unwrap();
            assert!(known.get(name).is_some(), "{}", field.id);
        }
    }
    assert!(unstated > 500, "{unstated}");
    // A captured field stays beside the types of the lab.
    let vlan = schema.get(&Kind::new("net/vlan")).unwrap();
    for name in ["mtu", "tag", "failsafe-timeout", "fwd-mode"] {
        assert!(vlan.get(name).is_some(), "{name}");
    }
    let tunnel = "ltm/profile/http#explicit-proxy/tunnel-name";
    let mut members = catalogue.records_of(Part::Model, "member");
    let member = members.find(|member| *member.id == *tunnel).unwrap();
    assert_eq!(member.get("form"), Some("link"));
    assert_eq!(member.get("to"), Some("net/tunnels/tunnel"));
}

/// A reply names a collection `fwActiveReference`, and F5's page `fw-active`.
#[test]
fn each_collection_of_parts_has_the_name_of_its_reply() {
    let mut pages = vec![];
    for kind in schema().kinds() {
        let parts = |f: &&bigip_object::Field| matches!(f.form, Form::Parts(_));
        let wrong = kind.fields.iter().filter(parts);
        let wrong = wrong.filter(|f| f.rest.contains('-'));
        pages.extend(wrong.map(|f| format!("{}#{}", kind.kind, f.name)));
    }
    assert!(pages.is_empty(), "{pages:?}");
}

#[test]
fn a_link_of_a_page_wins_over_the_one_kind_of_the_rest_reference() {
    let targets = |kind: &str, field: &str| {
        let known = schema().get(&Kind::new(kind)).unwrap();
        let targets = known.get(field).unwrap().form.targets().iter();
        targets.map(Kind::path).collect::<Vec<_>>()
    };
    let vlans = ["net/tunnels/tunnel", "net/vlan", "net/vlan-group"];
    for (kind, field) in [
        ("gtm/listener", "vlans"),
        ("ltm/lsn-pool", "egress-interfaces"),
        ("ltm/nat", "vlans"),
        ("ltm/snat", "vlans"),
    ] {
        assert_eq!(targets(kind, field), vlans, "{kind}");
    }
    assert_eq!(
        targets("net/vlan-group", "members"),
        ["net/tunnels/tunnel", "net/vlan"]
    );
    assert_eq!(targets("ltm/profile/html", "rules"), ["ltm/html-rule/*"]);
    let radius = targets("ltm/auth/radius", "servers");
    assert_eq!(radius, ["ltm/auth/radius-server"]);
}

#[test]
fn certificates_and_signed_scripts_have_their_links_and_words() {
    let field = |kind: &str, name: &str| schema().get(&Kind::new(kind)).unwrap().get(name).unwrap();
    let cert = "sys/file/ssl-cert";
    for (kind, name, to) in [
        (cert, "issuer-cert", cert),
        (cert, "cert-validators", "sys/crypto/cert-validator/ocsp"),
        ("ltm/rule", "signing-key", "sys/file/ssl-key"),
        ("cli/script", "signing-key", "sys/file/ssl-key"),
    ] {
        let to = [Kind::new(to)];
        match &field(kind, name).form {
            Form::Link(kinds) | Form::Links(kinds) => assert_eq!(kinds[..], to, "{kind} {name}"),
            other => panic!("{kind} {name}: {other:?}"),
        }
    }
    for (kind, name, word) in [
        (cert, "key-type", "ec-public"),
        (cert, "cert-validation-options", "ocsp"),
        ("cli/script", "total-signing-status", "one-cert-signed"),
        ("cli/script", "verification-status", "checksum-verified"),
    ] {
        let field = field(kind, name);
        assert!(
            field.keywords.iter().any(|known| &**known == word),
            "{kind} {name}"
        );
        assert!(!field.closed, "{kind} {name}");
    }
}

/// A closed set refuses every other word, so its default is one of its words.
#[test]
fn a_closed_set_of_words_has_its_default_and_an_open_set_is_not_marked() {
    let mut closed = 0;
    for kind in schema().kinds() {
        for field in kind.fields.iter().filter(|field| field.closed) {
            closed += 1;
            let what = format!("{} {}", kind.kind, field.name);
            assert!(matches!(field.form, Form::Text | Form::List(_)), "{what}");
            assert!(field.keywords.len() > 1, "{what}");
            let default = field.omitted.as_ref();
            assert!(
                default.is_none_or(|word| field.keywords.contains(word)),
                "{what}"
            );
        }
    }
    assert!(closed > 50, "{closed}");
    let field = |kind: &str, name: &str| schema().get(&Kind::new(kind)).unwrap().get(name).unwrap();
    assert!(field("ltm/pool", "service-down-action").closed);
    // `any` and `any6` are short forms of two masks.
    assert!(!field("ltm/virtual", "mask").closed);
}
