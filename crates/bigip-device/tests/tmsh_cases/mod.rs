// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod changes;
mod queries;

use bigip_device::{
    api::{Api, Class},
    http::Request,
    managed::{ReadDriver, ReadError, TmshDriver, TmshList, TmshTransport},
    transport::{Authentication, Client, Error, Options, Transport},
};
use bigip_model::{
    Report,
    lifecycle::{Kind, ObjectId, Observation},
};
use serde_json::json;

use super::{Script, Step, answered};

const TRANSCRIPT: &str = include_str!("../../../../fixtures/tmsh-virtual.txt");
const PATH: &str = "/Common/checkout_vs";
const COMMAND: &str = "tmsh list ltm virtual /Common/checkout_vs";
const BASH: &str = "/mgmt/tm/util/bash";

fn list_output() -> String {
    let start = "  ltm virtual checkout_vs {";
    let (_, body) = TRANSCRIPT.split_once(start).expect("captured virtual");
    let (body, _) = body
        .split_once("\n  ltm pool ")
        .expect("next captured stanza");
    format!("{start}{body}")
}

fn id() -> ObjectId {
    ObjectId {
        authority: "east".into(),
        partition: "Common".into(),
        kind: Kind::Virtual,
        name: PATH.into(),
    }
}

struct FixtureSsh(&'static str, String);

impl TmshTransport for FixtureSsh {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        assert_eq!(request.shell_command(), self.0);
        Ok(self.1.clone())
    }
}

fn request() -> serde_json::Value {
    json!({"command":"run","utilCmdArgs":format!(
        "-c \"if {COMMAND} 2>&1; then printf '\\n__tcl_lsp_tmsh_status=ok\\n'; else printf '\\n__tcl_lsp_tmsh_status=failed\\n'; fi\""
    )})
}

fn rest_output(output: &str) -> Step {
    Step::json(
        "POST",
        BASH,
        &json!({
            "kind": "tm:util:bash:runstate",
            "command": "run",
            "commandResult": output,
        }),
    )
    .sending(request())
}

#[test]
fn ssh_and_rest_carriers_return_the_same_managed_projection() {
    let output = list_output();
    let ssh = TmshDriver::new("writer".into(), FixtureSsh(COMMAND, output.clone()));
    let script = Script::new([rest_output(&format!(
        "{output}\n__tcl_lsp_tmsh_status=ok\n"
    ))]);
    let rest = TmshDriver::new("writer".into(), Api::new(&script));
    let fields = json!({"destination":null,"rule_paths":null});
    let expected = ssh.observe("writer", &id(), &fields).unwrap();
    assert_eq!(rest.observe("writer", &id(), &fields).unwrap(), expected);
    assert!(
        matches!(expected, Observation::Present { value, owner: None, restorable: false, .. }
        if value["destination"] == "/Common/192.0.2.24:19954"
        && value["rule_paths"].as_array().unwrap().len() == 1)
    );
    assert_eq!(script.0.borrow().len(), 0);
}

#[test]
fn rest_transport_requires_command_success_and_preserves_api_denials() {
    let output = list_output();
    let script = Script::new([
        rest_output(&output),
        rest_output(&format!("{output}\n__tcl_lsp_tmsh_status=failed\n")),
        answered(
            "POST",
            BASH,
            400,
            &json!({
                "code": 400, "message": "\"bash\" unexpected argument", "apiError": 26_214_401
            }),
        )
        .sending(request()),
    ]);
    let driver = TmshDriver::new("writer".into(), Api::new(&script));
    let fields = json!({"destination":null});
    for (class, diagnostic) in [
        (Class::Unrecognised, "exit status is missing"),
        (Class::Unrecognised, "tmsh refused the command"),
        (Class::Denied, "unexpected argument"),
    ] {
        let error = driver.observe("writer", &id(), &fields).unwrap_err();
        assert_eq!(error.class(), Some(class));
        assert!(Report::new(&error).to_string().contains(diagnostic));
    }
    assert_eq!(script.0.borrow().len(), 0);
}

#[test]
fn native_https_accepts_the_typed_read_but_still_blocks_a_raw_post() {
    let mut client = Client::new(
        "example.invalid:443",
        Authentication::Anonymous,
        &Options::default(),
    )
    .unwrap();
    client.close().unwrap();
    let raw = Request::post(BASH)
        .body(request().to_string().into_bytes())
        .unwrap();
    assert!(matches!(client.send(raw), Err(Error::MutationDisabled)));

    let driver = TmshDriver::new("writer".into(), Api::new(client));
    let error = driver
        .observe("writer", &id(), &json!({"destination":null}))
        .unwrap_err();
    assert!(
        Report::new(&error)
            .to_string()
            .contains("REST client is closed")
    );
}

#[test]
fn tmsh_driver_blocks_invalid_paths_and_distrusts_partial_output() {
    let fields = json!({"destination":null});
    let mock = Script::new([]);
    let driver = TmshDriver::new("writer".into(), Api::new(&mock));
    let forged = ObjectId {
        name: format!("{PATH}; invalid"),
        ..id()
    };
    assert_eq!(
        driver.observe("writer", &forged, &fields).unwrap(),
        Observation::Unknown
    );
    assert!(driver.observe("peer", &id(), &fields).is_err());

    let output = list_output();
    for body in [
        output.trim_end().trim_end_matches('}').to_owned(),
        format!("{output}\nother object {{ }}"),
        output.replace("checkout_vs", "another-virtual"),
    ] {
        let driver = TmshDriver::new("writer".into(), FixtureSsh(COMMAND, body));
        assert!(driver.observe("writer", &id(), &fields).is_err());
    }
}

#[test]
fn tmsh_pool_uses_the_shared_structured_monitor_policy() {
    let object = ObjectId {
        kind: Kind::Pool,
        name: "/Common/App/web".into(),
        ..id()
    };
    let driver = TmshDriver::new(
        "writer".into(),
        FixtureSsh(
            "tmsh list ltm pool /Common/App/web",
            "ltm pool /Common/App/web {
    monitor min 1 of { /Common/tcp /Common/App/https }
}
"
            .into(),
        ),
    );
    let policy = driver
        .observe("writer", &object, &json!({"monitor_policy":null}))
        .unwrap();
    assert!(matches!(policy, Observation::Present { value, .. }
    if value["monitor_policy"] == json!({
        "mode":"at_least", "minimum":1,"monitors":["/Common/tcp","/Common/App/https"]
    })));
}

#[test]
fn tmsh_pool_members_distinguish_explicit_empty_and_omitted_lists() {
    let object = ObjectId {
        kind: Kind::Pool,
        name: "/Common/App/web".into(),
        ..id()
    };
    let fields = json!({"member_endpoints":null});
    let observe = |members: &str| {
        let driver = TmshDriver::new(
            "writer".into(),
            FixtureSsh(
                "tmsh list ltm pool /Common/App/web",
                format!(
                    "ltm pool /Common/App/web {{\n    monitor /Common/tcp\n    {members}\n}}\n"
                ),
            ),
        );
        driver.observe("writer", &object, &fields).unwrap()
    };
    // `members none` states an empty list, as an empty block does.
    for members in ["members { }", "members none"] {
        assert!(matches!(
            observe(members),
            Observation::Present { value, owner: None, restorable: false, .. }
                if value == json!({"member_endpoints":[]})
        ));
    }
    assert_eq!(observe(""), Observation::Unknown);
    assert!(matches!(
        observe("members { /Common/App/unknown:80 { } }"),
        Observation::Present { value, .. }
            if value == json!({"member_endpoints":[{"name":"/Common/App/unknown:80","endpoint":null}]})
    ));
}

#[test]
fn the_source_of_a_rule_has_no_settings_of_tmsh() {
    let rule = ObjectId {
        partition: "Tenant".into(),
        kind: Kind::Rule,
        name: "/Tenant/trace".into(),
        ..id()
    };
    let output = "\
ltm rule /Tenant/trace {
    app-service none
    partition Tenant
when HTTP_REQUEST {
    set partition 1
}
}
";
    let command = "tmsh list ltm rule /Tenant/trace";
    let driver = TmshDriver::new("writer".into(), FixtureSsh(command, output.into()));
    let observed = driver
        .observe("writer", &rule, &json!({"source":null}))
        .unwrap();
    assert!(
        matches!(&observed, Observation::Present { value, .. } if *value == json!({
            "source":"when HTTP_REQUEST {\n    set partition 1\n}",
        })),
        "{observed:?}"
    );
}

#[test]
fn tmsh_names_without_a_folder_are_in_common() {
    let listener = ObjectId {
        partition: "Tenant".into(),
        name: "/Tenant/web".into(),
        ..id()
    };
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
    let command = "tmsh list ltm virtual /Tenant/web";
    let driver = TmshDriver::new("writer".into(), FixtureSsh(command, output.into()));
    let fields = json!({"destination":null,"pool":null,"rule_paths":null});
    let observed = driver.observe("writer", &listener, &fields).unwrap();
    assert!(
        matches!(&observed, Observation::Present { value, .. } if *value == json!({
            "destination":"/Common/192.0.2.10:443", "pool":"/Common/backend",
            "rule_paths":["/Common/redirect","/Tenant/trace"],
        })),
        "{observed:?}"
    );

    let pool = ObjectId {
        kind: Kind::Pool,
        name: "/Common/backend".into(),
        ..id()
    };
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
    let command = "tmsh list ltm pool /Common/backend";
    let driver = TmshDriver::new("writer".into(), FixtureSsh(command, output.into()));
    let fields = json!({"member_endpoints":null,"monitor_policy":null});
    let observed = driver.observe("writer", &pool, &fields).unwrap();
    assert!(
        matches!(&observed, Observation::Present { value, .. } if *value == json!({
            "member_endpoints":[{"name":"/Common/web1:8443","endpoint":"/Common/192.0.2.20:8443"}],
            "monitor_policy":{"mode":"at_least","minimum":1,"monitors":["/Common/http","/Tenant/check"]},
        })),
        "{observed:?}"
    );
}

#[test]
fn tmsh_service_names_give_the_same_ports_as_the_other_sources() {
    let output = format!("ltm virtual {PATH} {{\n    destination 192.0.2.10:https\n}}\n");
    let driver = TmshDriver::new("writer".into(), FixtureSsh(COMMAND, output));
    let listener = driver
        .observe("writer", &id(), &json!({"destination":null}))
        .unwrap();
    assert!(matches!(listener, Observation::Present { value, .. }
        if value == json!({"destination":"/Common/192.0.2.10:443"})));

    let pool = ObjectId {
        kind: Kind::Pool,
        name: "/Common/site.http".into(),
        ..id()
    };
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
    let command = "tmsh list ltm pool /Common/site.http";
    let driver = TmshDriver::new("writer".into(), FixtureSsh(command, output.into()));
    let members = driver
        .observe("writer", &pool, &json!({"member_endpoints":null}))
        .unwrap();
    assert!(
        matches!(&members, Observation::Present { value, .. }
        if *value == json!({"member_endpoints":[
            {"name":"/Common/2001:db8::20.443","endpoint":"/Common/[2001:db8::20]:443"},
            {"name":"/Common/web:80","endpoint":"/Common/192.0.2.20:80"},
            {"name":"/Common/web:no-such-service","endpoint":null}
        ]})),
        "{members:?}"
    );
}
