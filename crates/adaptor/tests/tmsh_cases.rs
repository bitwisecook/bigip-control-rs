// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_adaptor::{codec::tmsh::managed_read, projection::Projected};
use bigip_call::{Call, Problem};
use bigip_object::ObjectId;
use bigip_transport::{TmshReadCarrier, TmshReply};
use serde_json::json;

const TRANSCRIPT: &str = include_str!("../../../fixtures/tmsh-virtual.txt");
const PATH: &str = "/Common/checkout_vs";
const COMMAND: &str = "tmsh -q list ltm virtual /Common/checkout_vs";

fn list_output() -> String {
    let start = "  ltm virtual checkout_vs {";
    let (_, body) = TRANSCRIPT.split_once(start).expect("captured virtual");
    let (body, _) = body
        .split_once("\n  ltm pool ")
        .expect("next captured stanza");
    format!("{start}{body}")
}

fn id() -> ObjectId {
    ObjectId::new("east", "ltm/virtual", PATH)
}

struct FixtureSsh(&'static str, String);

impl TmshReadCarrier for FixtureSsh {
    fn read_tmsh(&self, _: &Call, shell: &str, _: &str) -> Result<TmshReply, Problem> {
        assert_eq!(shell, self.0);
        Ok(TmshReply {
            stdout: self.1.clone(),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

impl FixtureSsh {
    fn observe(&self, id: &ObjectId, fields: &serde_json::Value) -> Result<Projected, Problem> {
        managed_read(&Call::new(), self, id, fields)
    }
}

#[test]
fn captured_tmsh_output_projects_a_virtual() {
    let output = list_output();
    let ssh = FixtureSsh(COMMAND, output);
    let fields = json!({"destination":null,"rule_paths":null});
    let expected = ssh.observe(&id(), &fields).unwrap();
    assert!(matches!(expected, Projected::Present { value, .. }
        if value["destination"] == "/Common/192.0.2.24:19954"
        && value["rule_paths"].as_array().unwrap().len() == 1));
}

#[test]
fn tmsh_driver_blocks_invalid_paths_and_distrusts_partial_output() {
    let fields = json!({"destination":null});
    let driver = FixtureSsh("", String::new());
    let forged = ObjectId::new(
        id().authority.clone(),
        id().kind().as_str(),
        &format!("{PATH}; invalid"),
    );
    assert!(matches!(
        driver.observe(&forged, &fields).unwrap(),
        Projected::Unknown
    ));

    let output = list_output();
    for body in [
        output.trim_end().trim_end_matches('}').to_owned(),
        format!("{output}\nother object {{ }}"),
        output.replace("checkout_vs", "another-virtual"),
    ] {
        let driver = FixtureSsh(COMMAND, body);
        assert!(driver.observe(&id(), &fields).is_err());
    }
}

#[test]
fn tmsh_pool_uses_the_shared_structured_monitor_policy() {
    let object = ObjectId::new(id().authority.clone(), "ltm/pool", "/Common/App/web");
    let driver = FixtureSsh(
        "tmsh -q list ltm pool /Common/App/web",
        "ltm pool /Common/App/web {
    monitor min 1 of { /Common/tcp /Common/App/https }
}
"
        .into(),
    );
    let policy = driver
        .observe(&object, &json!({"monitor_policy":null}))
        .unwrap();
    assert!(matches!(policy, Projected::Present { value, .. }
    if value["monitor_policy"] == json!({
        "mode":"at_least", "minimum":1,"monitors":["/Common/tcp","/Common/App/https"]
    })));
}

#[test]
fn tmsh_pool_members_distinguish_explicit_empty_and_omitted_lists() {
    let object = ObjectId::new(id().authority.clone(), "ltm/pool", "/Common/App/web");
    let fields = json!({"member_endpoints":null});
    let observe = |members: &str| {
        let driver = FixtureSsh(
            "tmsh -q list ltm pool /Common/App/web",
            format!("ltm pool /Common/App/web {{\n    monitor /Common/tcp\n    {members}\n}}\n"),
        );
        driver.observe(&object, &fields).unwrap()
    };
    // `members none` states an empty list, as an empty block does.
    for members in ["members { }", "members none"] {
        assert!(matches!(
            observe(members),
            Projected::Present { value, .. }
                if value == json!({"member_endpoints":[]})
        ));
    }
    assert!(matches!(observe(""), Projected::Unknown));
    assert!(matches!(
        observe("members { /Common/App/unknown:80 { } }"),
        Projected::Present { value, .. }
            if value == json!({"member_endpoints":[{"name":"/Common/App/unknown:80","endpoint":null}]})
    ));
}

#[test]
fn the_source_of_a_rule_has_no_settings_of_tmsh() {
    let rule = ObjectId::new(id().authority.clone(), "ltm/rule", "/Tenant/trace");
    let output = "\
ltm rule /Tenant/trace {
    app-service none
    partition Tenant
when HTTP_REQUEST {
    set partition 1
}
}
";
    let command = "tmsh -q list ltm rule /Tenant/trace";
    let driver = FixtureSsh(command, output.into());
    let observed = driver.observe(&rule, &json!({"source":null})).unwrap();
    assert!(
        matches!(&observed, Projected::Present { value, .. } if *value == json!({
            "source":"when HTTP_REQUEST {\n    set partition 1\n}",
        })),
        "{observed:?}"
    );
}

#[test]
fn tmsh_names_without_a_folder_are_in_common() {
    let listener = ObjectId::new(id().authority.clone(), id().kind().as_str(), "/Tenant/web");
    let output = "\
ltm virtual /Tenant/web {
    destination 192.0.2.10:443
    pool backend
    rules {
        redirect
        /Tenant/trace
    }
}
";
    let command = "tmsh -q list ltm virtual /Tenant/web";
    let driver = FixtureSsh(command, output.into());
    let fields = json!({"destination":null,"pool":null,"rule_paths":null});
    let observed = driver.observe(&listener, &fields).unwrap();
    assert!(
        matches!(&observed, Projected::Present { value, .. } if *value == json!({
            "destination":"/Common/192.0.2.10:443", "pool":"/Common/backend",
            "rule_paths":["/Common/redirect","/Tenant/trace"],
        })),
        "{observed:?}"
    );

    let pool = ObjectId::new(id().authority.clone(), "ltm/pool", "/Common/backend");
    let output = "\
ltm pool backend {
    members {
        web1:8443 {
            address 192.0.2.20
        }
    }
    monitor min 1 of { http /Tenant/check }
}
";
    let command = "tmsh -q list ltm pool /Common/backend";
    let driver = FixtureSsh(command, output.into());
    let fields = json!({"member_endpoints":null,"monitor_policy":null});
    let observed = driver.observe(&pool, &fields).unwrap();
    assert!(
        matches!(&observed, Projected::Present { value, .. } if *value == json!({
            "member_endpoints":[{"name":"/Common/web1:8443","endpoint":"/Common/192.0.2.20:8443"}],
            "monitor_policy":{"mode":"at_least","minimum":1,"monitors":["/Common/http","/Tenant/check"]},
        })),
        "{observed:?}"
    );
}

#[test]
fn tmsh_service_names_give_the_same_ports_as_the_other_sources() {
    let output = format!("ltm virtual {PATH} {{\n    destination 192.0.2.10:https\n}}\n");
    let driver = FixtureSsh(COMMAND, output);
    let listener = driver.observe(&id(), &json!({"destination":null})).unwrap();
    assert!(matches!(listener, Projected::Present { value, .. }
        if value == json!({"destination":"/Common/192.0.2.10:443"})));

    let pool = ObjectId::new(id().authority.clone(), "ltm/pool", "/Common/site.http");
    let output = "\
ltm pool /Common/site.http {
    members {
        /Common/web:http {
            address 192.0.2.20
        }
        /Common/2001:db8::20.https {
            address 2001:db8::20
        }
        /Common/web:no-such-service {
            address 192.0.2.20
        }
    }
}
";
    let command = "tmsh -q list ltm pool /Common/site.http";
    let driver = FixtureSsh(command, output.into());
    let members = driver
        .observe(&pool, &json!({"member_endpoints":null}))
        .unwrap();
    assert!(
        matches!(&members, Projected::Present { value, .. }
        if *value == json!({"member_endpoints":[
            {"name":"/Common/2001:db8::20.443","endpoint":"/Common/[2001:db8::20]:443"},
            {"name":"/Common/web:80","endpoint":"/Common/192.0.2.20:80"},
            {"name":"/Common/web:no-such-service","endpoint":null}
        ]})),
        "{members:?}"
    );
}
