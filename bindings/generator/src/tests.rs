// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;

fn built() -> Interface {
    Interface::built().unwrap_or_else(|conflict| panic!("{conflict}"))
}

#[test]
fn every_kind_of_the_catalogue_has_a_class_and_no_name_conflicts() {
    let interface = built();
    let kinds = bigip_adaptor::catalogue().kinds();
    let aliases = kinds.iter().map(|k| k.aliases.len()).sum::<usize>();
    let families = kinds.iter().filter(|k| k.id.ends_with('*')).count() + aliases;
    assert!(interface.kind("ltm/profile/mapt").is_none());
    assert!(interface.kind("ltm/profile/map-t").is_some());
    assert_eq!(
        interface.len() + families,
        bigip_adaptor::catalogue().kinds().len()
    );
    assert!(interface.digest.starts_with("sha256:"));
}

#[test]
fn a_reviewed_kind_is_managed_and_its_fields_have_the_names_of_each_language() {
    let interface = built();
    let pool = interface.kind("ltm/pool").unwrap();
    assert_eq!(pool.access, Access::Manage);
    assert_eq!(pool.class(Language::Python), "Pool");
    assert_eq!(pool.class(Language::Go), "LtmPool");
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
