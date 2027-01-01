// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::shape::Shape;
use super::*;

fn built() -> Interface {
    Interface::built().unwrap_or_else(|conflict| panic!("{conflict}"))
}

#[test]
fn every_kind_of_the_catalogue_has_a_class_and_no_name_conflicts() {
    let interface = Interface::without_blocks();
    let kinds = bigip_adaptor::catalogue().kinds();
    let aliases = kinds.iter().map(|k| k.aliases.len()).sum::<usize>();
    let families = kinds.iter().filter(|k| k.id.ends_with('*')).count() + aliases;
    assert!(interface.kind("ltm/profile/mapt").is_none());
    assert!(interface.kind("ltm/profile/map-t").is_some());
    // The core has the kinds of a few entries that the catalogue lacks.
    let known: BTreeSet<&str> = kinds.iter().map(|kind| &*kind.id).collect();
    let classes = interface.modules.iter().flat_map(|module| &module.kinds);
    let added = classes.filter(|kind| !known.contains(&*kind.id)).count();
    assert!(added < 15, "{added} kinds are not in the catalogue");
    assert_eq!(interface.len() + families, kinds.len() + added);
    assert!(interface.digest.starts_with("sha256:"));
}

#[test]
fn a_nested_block_has_a_class_that_reads_its_fields() {
    let interface = built();
    let field = |kind: &str, id: &str| {
        let fields = &interface.kind(kind).unwrap().fields;
        fields.iter().find(|field| &*field.id == id).unwrap()
    };
    let proxy = field("ltm/profile/http", "explicit-proxy");
    assert_eq!(proxy.shape(), Shape::Block);
    assert!(!proxy.editable());
    let block = interface.kind(&proxy.to[0]).unwrap();
    assert_eq!(block.class(Language::Python), "ProfileHttpExplicitProxy");
    assert_eq!(block.access, Access::Read);
    assert_eq!(
        field(&block.id, "tunnel-name").to,
        ["net/tunnels/tunnel".into()]
    );
    let zones = field("net/dns-resolver", "forward-zones");
    assert_eq!(zones.shape(), Shape::BlockMap);
    let zone = interface.kind(&zones.to[0]).unwrap();
    assert_eq!(zone.class(Language::Python), "DnsResolverForwardZone");
    assert_eq!(field(&zone.id, "nameservers").shape(), Shape::BlockMap);
    assert!(zone.fields.iter().all(|field| &*field.id != "name"));
    let rules = field("apm/policy/policy-item", "rules");
    assert_eq!(rules.shape(), Shape::BlockList);
    // A program without the classes keeps the text of the source.
    let plain = Interface::without_blocks();
    assert!(plain.kind(&proxy.to[0]).is_none());
}

/// The catalogue can call the same field a structure and a list of blocks.
#[test]
fn each_field_with_blocks_in_the_schema_reads_them() {
    let interface = built();
    let mut blocks = 0;
    for kind in interface.modules.iter().flat_map(|module| &module.kinds) {
        let id = bigip_object::Kind::new(&kind.id);
        let Some(schema) = bigip_adaptor::schema().get(&id) else {
            continue;
        };
        let nested = schema.fields.iter().filter(|it| it.form.block().is_some());
        for planned in nested {
            let found = kind.fields.iter().find(|it| *it.id == *planned.name);
            let field = found.unwrap_or_else(|| panic!("{} has no {}", kind.id, planned.name));
            assert!(field.form.is_nested(), "{} {}", kind.id, field.id);
            blocks += 1;
        }
    }
    assert!(blocks > 500, "{blocks}");
    let variables = field_of("gtm/monitor/external", "user-defined");
    assert_eq!(variables.form, Form::Blocks { named: true });
}

#[test]
fn a_reviewed_kind_is_managed_and_its_fields_have_the_names_of_each_language() {
    let interface = built();
    let pool = interface.kind("ltm/pool").unwrap();
    assert_eq!(pool.access, Access::Manage);
    assert_eq!(pool.class(Language::Python), "Pool");
    assert_eq!(pool.class(Language::Go), "LTMPool");
    assert_eq!(pool.class(Language::C), "bigip_ltm_pool");
    let mode = pool
        .fields
        .iter()
        .find(|f| &*f.id == "load-balancing-mode")
        .unwrap();
    assert_eq!(mode.name(Language::Python), "load_balancing_mode");
    assert_eq!(mode.name(Language::JavaScript), "loadBalancingMode");
    assert_eq!(mode.name(Language::Go), "LoadBalancingMode");
    let members = pool.fields.iter().find(|f| &*f.id == "members").unwrap();
    assert_eq!(members.form, Form::Parts);
    assert_eq!(members.to, ["ltm/pool/members".into()]);
}

#[test]
fn a_code_field_has_the_name_of_the_kind_and_the_id_of_an_observation() {
    let interface = built();
    let code: Vec<_> = interface
        .modules
        .iter()
        .flat_map(|module| &module.kinds)
        .flat_map(|kind| kind.fields.iter().map(move |field| (&*kind.id, field)))
        .filter(|(_, field)| field.form == Form::Code)
        .map(|(kind, field)| (kind, &*field.id, field.name(Language::Rust)))
        .collect();
    let expected = ["cli/script", "gtm/rule", "ltm/rule"]
        .map(|kind| (kind, bigip_adaptor::CODE, "definition".to_owned()));
    assert_eq!(code, expected);
}

#[test]
fn names_of_members_reserved_words_and_runtime_types_change() {
    assert_eq!(names::field(Language::Python, "name"), "name_value");
    assert_eq!(names::field(Language::JavaScript, "name"), "nameValue");
    assert_eq!(names::field(Language::Python, "class"), "class_");
    assert_eq!(names::field(Language::Java, "default"), "default_");
    assert_eq!(names::field(Language::Cpp, "requires"), "requires_");
    assert_eq!(names::field(Language::JavaScript, "then"), "thenValue");
    // A field that folds to a member takes the suffix too.
    assert_eq!(names::field(Language::JavaScript, "proto"), "proto");
    assert_eq!(
        names::field(Language::Python, "field-state"),
        "field_state_value"
    );
    assert_eq!(names::field(Language::Go, "type"), "Type");
    assert_eq!(names::class(Language::Python, "cm/device"), "DeviceObject");
    assert_eq!(names::class(Language::Go, "cm/device"), "CmDevice");
    assert_eq!(
        names::class(Language::Go, "ltm/profile/client-ssl"),
        "LTMProfileClientSSL"
    );
    assert_eq!(names::field(Language::Go, "vlans"), "VLANs");
    assert_eq!(
        names::class(Language::Python, "ltm/monitor/http"),
        "MonitorHttp"
    );
    assert_eq!(names::module(Language::Java, "live-update"), "liveupdate");
    assert_eq!(
        names::module(Language::Python, "live-update"),
        "live_update"
    );
}

#[test]
fn the_class_of_a_part_is_in_the_singular() {
    let interface = built();
    for (id, class) in [
        ("ltm/pool/members", "LTMPoolMember"),
        ("ltm/virtual/profiles", "LTMVirtualProfile"),
        ("ltm/policy/rules/actions", "LTMPolicyRuleAction"),
        ("gtm/pool/https/members", "GTMPoolHTTPSMember"),
    ] {
        assert_eq!(interface.kind(id).unwrap().class(Language::Go), class);
    }
    for (path, one) in [
        ("a/policies", "a/policy"),
        ("a/risk-classes", "a/risk-class"),
        ("a/statuses", "a/status"),
        ("a/addresses", "a/address"),
        ("a/prefixes", "a/prefix"),
        ("a/status", "a/status"),
        ("a/file", "a/file"),
    ] {
        assert_eq!(names::singular(path), one);
    }
}

#[test]
fn two_names_that_fold_to_one_are_a_conflict() {
    let mut names = Names::new(Language::Python, "ltm/pool".into());
    names.add("a-b", "a_b".into()).unwrap();
    let conflict = names.add("ab", "ab".into()).unwrap_err();
    assert_eq!(conflict.items, ("a-b".into(), "ab".into()));
}

#[test]
fn a_default_that_follows_the_destination_is_in_no_binding() {
    let interface = built();
    let default = |id: &str, name: &str| {
        let field = interface
            .kind(id)
            .unwrap()
            .fields
            .iter()
            .find(|field| &*field.id == name);
        field.unwrap().default.clone()
    };
    for name in ["mask", "source", "translate-address", "translate-port"] {
        assert_eq!(default("ltm/virtual", name), None, "{name}");
    }
    assert_eq!(default("ltm/virtual-address", "mask"), None);
    assert_eq!(
        default("ltm/virtual", "source-port").as_deref(),
        Some("preserve")
    );
}

fn field_of(kind: &str, field: &str) -> Field {
    let interface = Interface::built().expect("no conflicts");
    let kind = interface.kind(kind).expect("the kind");
    let found = kind.fields.iter().find(|f| *f.id == *field);
    found.expect("the field").clone()
}

#[test]
fn a_family_of_links_has_each_of_its_kinds() {
    let profile = field_of("ltm/virtual/profiles", "profile");
    let has = |kind: &str| profile.to.iter().any(|to| **to == *kind);
    assert!(has("ltm/profile/client-ssl") && has("ltm/profile/tcp") && has("security/dos/profile"));
    assert!(profile.to.iter().all(|kind| !kind.ends_with('*')));
}

#[test]
fn an_entry_that_only_the_core_knows_is_a_part() {
    let profiles = field_of("ltm/virtual", "profiles");
    assert_eq!(profiles.form, Form::Parts);
    assert_eq!(profiles.to, [Box::from("ltm/virtual/profiles")]);
    let entries = field_of("ltm/profile/client-ssl", "cert-key-chain");
    assert_eq!(entries.form, Form::Parts);
}

#[test]
fn the_words_of_a_field_tell_a_switch_a_closed_set_and_an_extra_word() {
    let proxy = field_of("ltm/profile/client-ssl", "proxy-ssl").words;
    assert_eq!(proxy.switch(), Some(("enabled", "disabled")));
    let action = field_of("ltm/pool", "service-down-action").words;
    assert!(action.closed && action.switch().is_none());
    // `any` is a short form of one of the masks, so a mask is not one of the words.
    let mask = field_of("ltm/virtual", "mask").words;
    assert!(!mask.closed && mask.known.contains(&"any".into()));
    let timeout = field_of("ltm/profile/client-ssl", "handshake-timeout").words;
    assert_eq!(
        (timeout.closed, timeout.known),
        (false, vec!["indefinite".into()])
    );
}

#[test]
fn each_word_has_a_constant_of_its_own() {
    let interface = built();
    for kind in interface.modules.iter().flat_map(|module| &module.kinds) {
        for field in kind.fields.iter().filter(|f| f.has_words()) {
            let names: BTreeSet<_> = field.words.known.iter().map(|w| constant_name(w)).collect();
            let place = format!("{} {}", kind.id, field.id);
            assert_eq!(names.len(), field.words.known.len(), "{place}");
            for name in names {
                assert!(
                    name.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{place} {name}"
                );
            }
        }
    }
}
