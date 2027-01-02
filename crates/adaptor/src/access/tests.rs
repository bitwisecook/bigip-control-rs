// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_object::{ObjectRef, Value};
use bigip_planner::Change;
use serde_json::json;

use super::*;
use crate::port::Guarantee;

fn account(name: &str) -> AccountRef {
    AccountRef {
        name: name.into(),
        authority: "east-a".into(),
    }
}

fn access(role: &str, partition: &str) -> Access {
    Access::new(
        account("tenant"),
        LoginShell::Tmsh,
        BTreeMap::from([(Partition::named(partition), role.into())]),
    )
}

fn member_op(pool: &str, field: &str) -> Operation {
    let target = ObjectRef::new("ltm/pool", pool).part("ltm/pool/members", "/P/web1:443");
    Operation {
        target,
        field: Some(field.into()),
        change: Change::Set(Value::Text("user-disabled".into())),
        inverse: Change::Set(Value::Text("user-enabled".into())),
    }
}

fn unit(op: Operation) -> Unit {
    Unit {
        key: op.owner().clone(),
        route: "route:test:1".into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: Some(1),
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![],
        footprint: vec![],
        expect: vec![],
        needs: vec![],
        operations: vec![op],
    }
}

#[test]
fn the_catalogue_gives_each_role_of_the_lab_study() {
    let roles = roles();
    for id in [
        "admin",
        "manager",
        "application-editor",
        "operator",
        "irule-manager",
        "certificate-manager",
    ] {
        assert!(roles.role(id).is_some(), "{id}");
    }
    let admin = roles.role("admin").unwrap();
    assert_eq!(admin.scope, Scope::All);
    assert!(admin.device_shell);
    assert!(admin.shells.contains(&LoginShell::Bash));
    let manager = roles.role("manager").unwrap();
    assert!(!manager.device_shell);
    assert!(!manager.shells.contains(&LoginShell::Bash));
    assert!(!manager.drivers.contains("tmctl"));
    assert_eq!(manager.save, Save::Partition);
}

#[test]
fn rest_leaves_out_a_shell_of_none() {
    // The built-in admin of 21.1.0.4, as REST gives it.
    let admin = Access::from_rest(
        account("admin"),
        &json!({
            "kind": "tm:auth:user:userstate",
            "name": "admin",
            "description": "Admin User",
            "partitionAccess": [{"name": "all-partitions", "role": "admin"}],
        }),
    )
    .unwrap();
    assert_eq!(admin.shell, LoginShell::None);
    assert_eq!(admin.roles.keys().next(), Some(&Partition::All));
    let tmsh = Access::from_tmsh(
        account("admin"),
        "auth user admin { partition-access { all-partitions { role admin } } shell none }",
    )
    .unwrap();
    assert_eq!(tmsh, admin);
}

#[test]
fn a_role_reads_from_the_rest_and_tmsh_forms_of_the_user() {
    let rest = Access::from_rest(
        account("ta-mgr"),
        &json!({
            "kind": "tm:auth:user:userstate",
            "name": "ta-mgr",
            "partitionAccess": [{"name": "tenant-a", "role": "manager"}],
            "shell": "tmsh",
        }),
    )
    .unwrap();
    let one_line = "auth user ta-mgr { description ta-mgr partition Common \
                    partition-access { tenant-a { role manager } } session-limit -1 shell tmsh }";
    let lines = "auth user ta-mgr {\n    partition-access {\n        tenant-a {\n            \
                 role manager\n        }\n    }\n    shell tmsh\n}\n";
    for text in [one_line, lines] {
        let tmsh = Access::from_tmsh(account("ta-mgr"), text).unwrap();
        assert_eq!(tmsh, rest);
    }
    assert_eq!(rest.shell, LoginShell::Tmsh);
    assert_eq!(
        rest.roles,
        BTreeMap::from([(Partition::named("tenant-a"), "manager".into())])
    );
    assert!(!rest.sftp());
    assert!(!rest.device_shell());
    let admin = Access::from_tmsh(
        account("adm"),
        "auth user adm { partition-access { all-partitions { role admin } } shell bash }",
    )
    .unwrap();
    assert_eq!(admin.roles.keys().next(), Some(&Partition::All));
    assert!(admin.sftp());
    assert!(admin.device_shell());
    assert!(Access::from_tmsh(account("x"), "auth user x { }").is_err());
}

/// A role, a kind, an operation, a field, and whether the role may do it.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
);

const CASES: [Case; 22] = [
    (
        "manager",
        "ltm/virtual",
        "set-field",
        Some("description"),
        true,
    ),
    ("manager", "ltm/pool/members", "add-part", None, true),
    ("manager", "ltm/monitor/http", "create", None, true),
    ("manager", "ltm/snatpool", "create", None, false),
    ("manager", "net/route-domain", "create", None, false),
    ("manager", "sys/file/ssl-key", "create", None, false),
    (
        "application-editor",
        "ltm/pool/members",
        "add-part",
        None,
        true,
    ),
    (
        "application-editor",
        "ltm/pool/members",
        "remove-part",
        None,
        true,
    ),
    (
        "application-editor",
        "ltm/pool/members",
        "set-member-field",
        Some("session"),
        true,
    ),
    (
        "application-editor",
        "ltm/pool/members",
        "set-member-field",
        Some("ratio"),
        false,
    ),
    ("application-editor", "ltm/pool", "create", None, false),
    (
        "application-editor",
        "ltm/virtual",
        "set-field",
        Some("pool"),
        false,
    ),
    (
        "application-editor",
        "ltm/data-group/internal",
        "set-field",
        Some("records"),
        true,
    ),
    (
        "application-editor",
        "ltm/data-group/internal",
        "create",
        None,
        false,
    ),
    (
        "operator",
        "ltm/pool/members",
        "set-member-field",
        Some("state"),
        true,
    ),
    ("operator", "ltm/pool/members", "add-part", None, false),
    ("irule-manager", "ltm/rule", "create", None, true),
    (
        "irule-manager",
        "ltm/data-group/internal",
        "delete",
        None,
        true,
    ),
    ("irule-manager", "ltm/pool", "create", None, false),
    (
        "certificate-manager",
        "sys/crypto/key",
        "create",
        None,
        true,
    ),
    ("certificate-manager", "ltm/pool", "create", None, false),
    ("admin", "net/route-domain", "create", None, true),
];

#[test]
fn each_role_changes_only_what_the_lab_study_found() {
    let cases = CASES;
    for (role, kind, operation, field, permitted) in cases {
        let access = access(role, "tenant-a");
        let result = access.grants.check(kind, operation, field, "tenant-a");
        assert_eq!(
            result.is_ok(),
            permitted,
            "{role} {operation} {kind} {field:?}"
        );
        if let Err(problem) = result {
            assert_eq!(problem.class, Class::Denied);
            assert_eq!(problem.code, "bigip.access.not-in-role");
            assert_eq!(problem.retry, Advice::Never);
            assert!(problem.message.contains("tenant-a"), "{}", problem.message);
        }
    }
}

#[test]
fn a_partition_role_changes_nothing_in_common_or_another_partition() {
    let manager = access("manager", "tenant-a");
    let common = manager.grants.check("ltm/pool", "create", None, "Common");
    assert_eq!(common.unwrap_err().code, "bigip.access.not-in-role");
    let other = manager.grants.check("ltm/pool", "create", None, "tenant-b");
    assert_eq!(other.unwrap_err().code, "bigip.access.partition");
    assert_eq!(
        manager.grants.visible(),
        Some(BTreeSet::from(["Common".into(), "tenant-a".into()]))
    );
    let admin = access("admin", "all-partitions");
    assert!(
        admin
            .grants
            .check("ltm/pool", "create", None, "Common")
            .is_ok()
    );
    assert_eq!(admin.grants.visible(), None);
}

#[test]
fn qualify_checks_each_operation_of_a_unit() {
    let operator = access("operator", "tenant-a");
    assert!(
        operator
            .grants
            .check_unit(&unit(member_op("/tenant-a/web", "session")))
            .is_ok()
    );
    let refused = operator
        .grants
        .check_unit(&unit(member_op("/tenant-a/web", "ratio")))
        .unwrap_err();
    assert_eq!(refused.code, "bigip.access.not-in-role");
    assert_eq!(refused.operation.as_deref(), Some("adaptor.qualify"));
    assert!(refused.message.contains("Operator"), "{}", refused.message);
}

/// A setting of the device is in no partition, and its key has one word, such
/// as `/ntp`.
#[test]
fn a_device_setting_needs_a_role_for_the_whole_device() {
    use bigip_planner::baseline::*;
    for (kind, name) in [
        (PROVISION, "ltm"),
        (PROVISION, "/ltm"),
        (network::KIND, "/ntp"),
        (network::KIND, "/dns"),
        (license::KIND, "/device"),
        (trust::KIND, "/device"),
        (device_groups::KIND, "/device"),
        (failover::KIND, "/device"),
        (traffic_groups::KIND, "/device"),
        (software::KIND, "/device"),
        (software_boot::KIND, "/device"),
        (extensions::KIND, "/extension-packages"),
        (onboarding::KIND, "/declarative-onboarding"),
        (first_contact::KIND, "/admin"),
        (bigip_planner::iapps_lx::KIND, "/name/web"),
    ] {
        let mut op = member_op("/P/web", "level");
        op.target = ObjectRef::new(kind, name);
        let unit = unit(op);
        let check = |role: &str, scope: &str| access(role, scope).grants.check_unit(&unit);
        assert_eq!(check("admin", "all-partitions"), Ok(()), "{kind}");
        // The lab shows only these changes for this role.
        let shown = [
            network::KIND,
            device_groups::KIND,
            failover::KIND,
            trust::KIND,
            PROVISION,
        ];
        let limited = check("resource-admin", "all-partitions").map_err(|problem| problem.code);
        if shown.contains(&kind) {
            assert_eq!(limited, Ok(()), "{kind}");
        } else {
            assert_eq!(limited.unwrap_err(), "bigip.access.not-in-role", "{kind}");
        }
        for scope in ["Common", "tenant-a"] {
            let refused = check("admin", scope).unwrap_err();
            assert_eq!(refused.code, "bigip.access.partition");
            assert_eq!(
                refused.message,
                "the account has no role for the whole device"
            );
        }
        let manager = check("manager", "all-partitions").unwrap_err();
        assert_eq!(manager.code, "bigip.access.not-in-role");
    }
}

#[test]
fn a_reset_of_counters_needs_a_manager_of_the_partition_of_the_object() {
    use bigip_planner::baseline::counters::{Counted, CounterReset};
    use bigip_planner::baseline::step::DeviceStep;
    for kind in [Counted::Virtual, Counted::Pool, Counted::Rule] {
        let check = |role: &str, scope: &str, name: &str| {
            let mut op = member_op("/P/web", "ensure");
            op.target = CounterReset {
                kind,
                name: name.into(),
            }
            .key();
            let result = access(role, scope).grants.check_unit(&unit(op));
            result.map_err(|problem| problem.code)
        };
        let own = "/tenant-a/app/web";
        assert_eq!(check("admin", "all-partitions", own), Ok(()));
        assert_eq!(check("manager", "tenant-a", own), Ok(()));
        for (role, name, code) in [
            ("manager", "/tenant-b/web", "bigip.access.partition"),
            ("manager", "/Common/web", "bigip.access.not-in-role"),
            ("guest", own, "bigip.access.not-in-role"),
            ("operator", own, "bigip.access.not-in-role"),
        ] {
            assert_eq!(check(role, "tenant-a", name).unwrap_err(), code, "{role}");
        }
    }
}

/// The install needs the shell of the device, so the grants of a certificate
/// manager on the files themselves are not enough.
#[test]
fn a_file_object_needs_an_administrator_of_its_partition() {
    let mut op = member_op("/P/web", "ensure");
    op.target = ObjectRef::new(
        bigip_planner::baseline::file_objects::KIND,
        "/ssl-key/tenant-a/web-2.key",
    );
    let unit = unit(op);
    assert_eq!(unit.partition(), "tenant-a");
    let check = |role: &str, scope: &str| {
        let refused = access(role, scope).grants.check_unit(&unit);
        refused.map_err(|problem| problem.code)
    };
    assert_eq!(check("admin", "all-partitions"), Ok(()));
    for role in ["certificate-manager", "manager", "resource-admin"] {
        assert_eq!(
            check(role, "all-partitions").unwrap_err(),
            "bigip.access.not-in-role",
            "{role}"
        );
    }
    assert_eq!(
        check("certificate-manager", "tenant-b").unwrap_err(),
        "bigip.access.partition"
    );
}

#[test]
fn a_device_refusal_of_an_operation_out_of_the_role_is_by_role() {
    let editor = access("application-editor", "tenant-a");
    let native = Problem::new(
        Class::Invalid,
        "bigip.tmsh.error",
        "Syntax Error: \"virtual\" unexpected argument",
    );
    let op = Operation {
        target: ObjectRef::new("ltm/virtual", "/tenant-a/vs"),
        field: Some("pool".into()),
        change: Change::Set(Value::Text("/tenant-a/green".into())),
        inverse: Change::Set(Value::Text("/tenant-a/blue".into())),
    };
    let classified = editor.grants.classify(native.clone(), &op);
    assert_eq!(classified.class, Class::Denied);
    assert_eq!(classified.code, "bigip.access.not-in-role");
    // An operation that the role permits keeps the problem of the device.
    let member = member_op("/tenant-a/web", "session");
    assert_eq!(editor.grants.classify(native.clone(), &member), native);

    // BIG-IP 21.1.0.4 gives a REST change out of the role as a 400.
    let body = br#"{"code":400,"message":"\"virtual\" unexpected argument"}"#;
    let native = bigip_driver_rest::native_error(400, body, bigip_call::RetryClass::Once);
    let classified = editor.grants.classify(native.clone(), &op);
    assert_eq!(native.class, Class::Refused);
    assert_eq!(classified.class, Class::Denied);
    assert_eq!(classified.delivery, native.delivery);
    assert_eq!(classified.native.status, Some(400));
    assert_eq!(editor.grants.classify(native.clone(), &member), native);
}

#[test]
fn a_tenant_saves_only_its_partitions() {
    let manager = access("manager", "tenant-a");
    let partitions = BTreeSet::from(["tenant-a".into()]);
    assert_eq!(
        manager.grants.save_command(&partitions).as_deref(),
        Some("save sys config partitions { tenant-a }")
    );
    let scoped = Some(json!({"command": "save", "options": [{"partitions": "{ tenant-a }"}]}));
    assert_eq!(manager.grants.rest_save(&partitions), scoped);
    let admin = access("admin", "all-partitions");
    assert_eq!(
        admin.grants.save_command(&partitions).as_deref(),
        Some("save sys config partitions { tenant-a }")
    );
    assert_eq!(admin.grants.rest_save(&partitions), scoped);
    let with_common = BTreeSet::from(["Common".into(), "tenant-a".into()]);
    assert_eq!(
        admin.grants.save_command(&with_common).as_deref(),
        Some("save sys config")
    );
    let full = Some(json!({"command": "save"}));
    assert_eq!(admin.grants.rest_save(&with_common), full);
    assert_eq!(admin.grants.save_command(&BTreeSet::new()), None);
    assert_eq!(admin.grants.rest_save(&BTreeSet::new()), None);
}

#[test]
fn a_save_requires_a_grant_for_each_named_partition() {
    let manager = Access::new(
        account("tenant"),
        LoginShell::Tmsh,
        BTreeMap::from([
            (Partition::named("tenant-a"), "manager".into()),
            (Partition::named("tenant-b"), "operator".into()),
        ]),
    );
    let allowed = BTreeSet::from(["tenant-a".into(), "tenant-b".into()]);
    assert_eq!(
        manager.grants.save_command(&allowed).as_deref(),
        Some("save sys config partitions { tenant-a tenant-b }")
    );
    assert_eq!(
        manager.grants.rest_save(&allowed),
        Some(json!({"command": "save", "options": [{"partitions": "{ tenant-a tenant-b }"}]}))
    );
    for denied in [
        BTreeSet::from(["tenant-c".into()]),
        BTreeSet::from(["tenant-a".into(), "tenant-c".into()]),
        BTreeSet::from(["tenant-a".into(), "Common".into()]),
    ] {
        assert_eq!(manager.grants.save_command(&denied), None);
        assert_eq!(manager.grants.rest_save(&denied), None);
    }
}

#[test]
fn only_an_all_partition_grant_can_make_a_full_save() {
    let common = BTreeSet::from(["Common".into()]);
    let scoped = access("admin", "Common");
    assert_eq!(
        scoped.grants.save_command(&common).as_deref(),
        Some("save sys config partitions { Common }")
    );
    assert_eq!(
        scoped.grants.rest_save(&common),
        Some(json!({"command": "save", "options": [{"partitions": "{ Common }"}]}))
    );

    let admin = access("admin", "all-partitions");
    for invalid in ["", "all", "all-partitions"] {
        let scope = BTreeSet::from(["Common".into(), invalid.into()]);
        assert_eq!(admin.grants.save_command(&scope), None);
        assert_eq!(admin.grants.rest_save(&scope), None);
    }
}

#[test]
fn statistics_and_shells_follow_the_role() {
    let manager = access("manager", "tenant-a");
    assert!(manager.grants.statistics_driver("rest"));
    assert!(manager.grants.statistics_driver("tmsh"));
    assert!(!manager.grants.statistics_driver("tmctl"));
    let operator = access("operator", "tenant-a");
    assert!(!operator.grants.merge());
    let admin = access("admin", "all-partitions");
    assert!(admin.grants.statistics_driver("tmctl"));
    assert!(admin.device_shell());
}

fn mechanisms() -> Vec<Mechanism> {
    vec![
        Mechanism {
            id: "selection@1".into(),
            prepare: vec![
                MechanismNeed::new("ltm/pool", "create"),
                MechanismNeed::new("ltm/data-group/internal", "create"),
            ],
            release: vec![
                MechanismNeed::field("ltm/virtual", "set-field", "pool"),
                MechanismNeed::field("ltm/data-group/internal", "set-field", "records"),
            ],
        },
        Mechanism {
            id: "weighted@1".into(),
            prepare: vec![
                MechanismNeed::new("ltm/rule", "create"),
                MechanismNeed::new("ltm/data-group/internal", "create"),
                MechanismNeed::field("ltm/virtual", "set-field", "rules"),
            ],
            release: vec![MechanismNeed::field(
                "ltm/data-group/internal",
                "set-field",
                "records",
            )],
        },
        Mechanism {
            id: "availability@1".into(),
            prepare: vec![MechanismNeed::new("ltm/pool/members", "add-part")],
            release: vec![MechanismNeed::field(
                "ltm/pool/members",
                "set-member-field",
                "session",
            )],
        },
    ]
}

#[test]
fn each_role_selects_the_mechanism_of_the_lab_study() {
    let mechanisms = mechanisms();
    let selected = |role: &str| {
        let access = access(role, "tenant-a");
        let selected = access.grants.select(&mechanisms, "tenant-a").unwrap();
        (selected.mechanism.id.to_string(), selected.provider.len())
    };
    assert_eq!(selected("manager"), ("selection@1".into(), 0));
    // The provider makes the rule, the data group and the attachment.
    assert_eq!(selected("application-editor"), ("weighted@1".into(), 3));
    // The provider makes the pool with both sets of members.
    assert_eq!(selected("operator"), ("availability@1".into(), 1));
    let none = access("certificate-manager", "tenant-a")
        .grants
        .select(&mechanisms, "tenant-a")
        .unwrap_err();
    assert_eq!(none.code, "bigip.access.no-mechanism");
    assert!(none.message.contains("Operator"), "{}", none.message);
}
