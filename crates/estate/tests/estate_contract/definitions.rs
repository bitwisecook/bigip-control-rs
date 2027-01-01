// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_estate::definitions::{
    AssignmentGrant, Catalog, DefinitionError, DefinitionGrant, DocumentRole, read_stream,
};

macro_rules! example {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../docs/design/estate-stdlib/examples/",
            $name,
            ".yaml"
        ))
    };
}

#[test]
fn all_example_streams_have_their_declared_roles() {
    use DocumentRole::{Assignment, ClaimSet, Definition, Mandate, Snapshot};
    for (name, input, roles) in [
        (
            "portable-roots",
            example!("portable-roots"),
            &[Definition; 4][..],
        ),
        (
            "portable-assignments",
            example!("portable-assignments"),
            &[
                Assignment, Assignment, Assignment, Assignment, Snapshot, ClaimSet,
            ],
        ),
        ("workloads", example!("workloads"), &[Definition; 3]),
        ("shared", example!("shared"), &[Definition; 6]),
        ("onboarding", example!("onboarding"), &[Definition]),
        ("policy", example!("policy"), &[Definition; 2]),
        ("estates", example!("estates"), &[Definition; 3]),
        ("four-tier", example!("four-tier"), &[Definition]),
        (
            "four-tier-snapshot",
            example!("four-tier-snapshot"),
            &[Snapshot, ClaimSet],
        ),
        (
            "placements",
            example!("placements"),
            &[Snapshot, ClaimSet, Snapshot, ClaimSet, Snapshot, ClaimSet],
        ),
        ("mandates", example!("mandates"), &[Mandate; 4]),
        ("observations", example!("observations"), &[Snapshot]),
        ("assignment", example!("assignment"), &[Assignment; 32]),
    ] {
        let documents = read_stream(name, input, roles).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(documents.len(), roles.len(), "{name}");
    }
}

#[test]
fn yaml_reports_duplicate_paths_in_the_second_document() {
    let bad = "snapshot: a@1\nscope: {}\n---\nsnapshot: b@1\nscope: {domain: a, \"domain\": b}\n";
    match read_stream("data.yaml", bad, &[DocumentRole::Snapshot; 2]).unwrap_err() {
        DefinitionError::DuplicateKey { first, second } => {
            assert_eq!(first.path, "/scope/domain");
            assert_eq!(second.path, "/scope/domain");
            assert_eq!(second.file, "data.yaml");
            assert_eq!(second.document, 2);
            assert_eq!(second.position.line, 5);
            assert!(second.position.column > first.position.column);
        }
        error => panic!("unexpected error {error}"),
    }
}

#[test]
fn yaml_rejects_aliases_tags_merge_keys_and_unbounded_values() {
    for input in [
        "%YAML 1.1\n---\nsnapshot: data@1\nscope: {}",
        "snapshot: &pin data@1\nscope: {domain: *pin}",
        "snapshot: !run data@1\nscope: {}",
        "snapshot: !!str data@1\nscope: {}",
        "snapshot: data@1\nscope: {<<: {domain: example}}",
        "snapshot: data@1\nscope: {false: example}",
        "snapshot: data@1\nscope: {domain: .inf}",
        "snapshot: data@1\nscope: {domain: 18446744073709551616}",
        "snapshot: data@1\nscope: {domain: 4.5e9}",
    ] {
        assert!(
            matches!(
                read_stream("bad.yaml", input, &[DocumentRole::Snapshot]),
                Err(DefinitionError::Input { .. })
            ),
            "accepted {input}"
        );
    }
    let deep = format!(
        "snapshot: data@1\nscope: {{domain: {}null{}}}",
        "[".repeat(49),
        "]".repeat(49)
    );
    assert!(matches!(
        read_stream("deep.yaml", &deep, &[DocumentRole::Snapshot]),
        Err(DefinitionError::Input {
            reason: "definition nesting limit exceeded",
            ..
        })
    ));
}

#[test]
fn literal_text_and_opaque_revisions_do_not_coerce() {
    let definition = "api: estate.design/draft-3\nkind: estate\nid: branch\nowner: netops\nrevision: \"0001\"\nspec: {}";
    let record = read_stream("definition.yaml", definition, &[DocumentRole::Definition])
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(record.value()["revision"], "0001");
    assert_eq!(record.location("/revision").unwrap().position.line, 5);
    let unquoted = definition.replace("\"0001\"", "1");
    assert!(matches!(
        read_stream("bad.yaml", &unquoted, &[DocumentRole::Definition]),
        Err(DefinitionError::Input { at, .. }) if at.path == "/revision"
    ));
}

#[test]
fn yaml_rejects_unknown_listener_fields_and_out_of_range_ports() {
    let example = example!("workloads");
    let field = example.replacen("port: 443", "port: 443\n      scriptPath: do-not-load", 1);
    let port = example.replacen("port: 443", "port: 65536", 1);
    assert!(matches!(
        read_stream("workloads.yaml", &field, &[DocumentRole::Definition; 3]),
        Err(DefinitionError::UnknownField { at }) if at.path == "/spec/listeners/web/scriptPath"
    ));
    assert!(matches!(
        read_stream("workloads.yaml", &port, &[DocumentRole::Definition; 3]),
        Err(DefinitionError::Input { at, .. }) if at.path == "/spec/listeners/web/port"
    ));
}

#[test]
fn canonical_identity_preserves_string_types_and_sequence_order() {
    let digest =
        |text| read_stream("snapshot.yaml", text, &[DocumentRole::Snapshot]).unwrap()[0].digest();
    let original = "snapshot: a@1\nscope: {domain: \"é\\twest\", sites: [east, west]}";
    let reordered = "scope: {sites: [east, west], domain: \"é\\twest\"}\nsnapshot: 'a@1'";
    assert_eq!(digest(original), digest(reordered));
    assert_ne!(
        digest(original),
        digest("snapshot: a@1\nscope: {domain: \"é\\twest\", sites: [west, east]}"),
    );
    assert_ne!(
        digest("snapshot: a@1\nscope: {}\ncapacity: 1"),
        digest("snapshot: a@1\nscope: {}\ncapacity: '1'"),
    );
}

#[test]
fn help_resolves_independently_of_store_from_the_same_portable_roots() {
    use DocumentRole::{Assignment, ClaimSet, Definition, Snapshot};
    let mut catalog = Catalog::default();
    let mut grants = BTreeMap::new();
    for doc in read_stream("roots.yaml", example!("portable-roots"), &[Definition; 4]).unwrap() {
        let grant = DefinitionGrant {
            owner: doc.value()["owner"].as_str().unwrap().into(),
            content: doc.digest(),
        };
        let pin = catalog.insert_definition("example", None, doc).unwrap();
        grants.insert(pin, grant);
    }
    let assignments = read_stream(
        "assignments.yaml",
        example!("portable-assignments"),
        &[
            Assignment, Assignment, Assignment, Assignment, Snapshot, ClaimSet,
        ],
    )
    .unwrap();
    let mut selections = assignments.into_iter().skip(2).take(2);
    let store = selections.next().unwrap();
    let help = selections.next().unwrap();
    let store_digest = store.digest();
    let store_key = catalog.insert_assignment(store).unwrap();
    let store_grant = AssignmentGrant {
        assignment: store_key.clone(),
        content: store_digest,
        definitions: grants.clone(),
    };
    let before = catalog.resolve(&store_key, &store_grant).unwrap();
    let store_definition = before.definition.digest();
    let branch_estate = before.estate.digest();

    let help_digest = help.digest();
    let help_key = catalog.insert_assignment(help).unwrap();
    let help_grant = AssignmentGrant {
        assignment: help_key.clone(),
        content: help_digest,
        definitions: grants,
    };
    let help = catalog.resolve(&help_key, &help_grant).unwrap();
    let store = catalog.resolve(&store_key, &store_grant).unwrap();

    assert_eq!(help.definition.value()["id"], "support/help");
    assert_eq!(help.estate.digest(), branch_estate);
    assert_eq!(store.definition.digest(), store_definition);
    assert_eq!(store.assignment.digest(), store_digest);
    assert_ne!(help.assignment.digest(), store.assignment.digest());

    assert!(matches!(
        catalog.resolve(&help_key, &store_grant),
        Err(DefinitionError::OutsideGrant { .. })
    ));
    let mut wrong_owner = help_grant;
    wrong_owner
        .definitions
        .iter_mut()
        .find(|(pin, _)| pin.id == "support/help")
        .unwrap()
        .1
        .owner = "commerce".into();
    assert!(matches!(
        catalog.resolve(&help_key, &wrong_owner),
        Err(DefinitionError::OutsideGrant { at }) if at.path == "/definition"
    ));
}

#[test]
fn an_immutable_pin_can_be_replayed_but_cannot_be_overwritten() {
    let original = example!("onboarding");
    let replaced = original.replace("match-pinned-member", "match-other-member");
    let parse = |file, content| {
        read_stream(file, content, &[DocumentRole::Definition])
            .unwrap()
            .pop()
            .unwrap()
    };
    let mut catalog = Catalog::default();
    let pin = catalog
        .insert_definition("example", None, parse("a.yaml", original))
        .unwrap();
    assert_eq!(
        catalog
            .insert_definition("example", None, parse("b.yaml", original))
            .unwrap(),
        pin,
    );
    assert!(matches!(
        catalog.insert_definition("example", None, parse("replacement.yaml", &replaced)),
        Err(DefinitionError::PinConflict { first, second })
            if first.file == "a.yaml" && second.file == "replacement.yaml"
    ));
    assert!(
        catalog
            .insert_definition("other", None, parse("other.yaml", &replaced))
            .is_ok()
    );
}

#[test]
fn the_same_shop_pin_resolves_across_all_four_estates() {
    let mut catalog = Catalog::default();
    let mut grants = BTreeMap::new();
    for (yaml, count) in [
        (example!("workloads"), 3),
        (example!("estates"), 3),
        (example!("four-tier"), 1),
    ] {
        for doc in read_stream("roots.yaml", yaml, &vec![DocumentRole::Definition; count]).unwrap()
        {
            let grant = DefinitionGrant {
                owner: doc.value()["owner"].as_str().unwrap().into(),
                content: doc.digest(),
            };
            let pin = catalog.insert_definition("example", None, doc).unwrap();
            grants.insert(pin, grant);
        }
    }

    let assignments = read_stream(
        "assignment.yaml",
        example!("assignment"),
        &[DocumentRole::Assignment; 32],
    )
    .unwrap();
    let mut estate_ids = BTreeMap::new();
    let mut workload_pins = BTreeMap::new();
    for assignment in assignments
        .into_iter()
        .filter(|doc| doc.value()["definition"]["kind"] == "workload")
    {
        let content = assignment.digest();
        let key = catalog.insert_assignment(assignment).unwrap();
        let resolved = catalog
            .resolve(
                &key,
                &AssignmentGrant {
                    assignment: key.clone(),
                    content,
                    definitions: grants.clone(),
                },
            )
            .unwrap();
        assert_eq!(resolved.definition.value()["id"], "commerce/shop");
        let revision = resolved.definition.value()["revision"].as_str().unwrap();
        workload_pins
            .entry(revision.to_owned())
            .or_insert_with(Vec::new)
            .push(resolved.definition.digest());
        estate_ids
            .entry(resolved.estate.value()["id"].as_str().unwrap().to_owned())
            .or_insert_with(Vec::new)
            .push(resolved.definition.digest());
    }
    assert_eq!(
        estate_ids.keys().map(String::as_str).collect::<Vec<_>>(),
        ["four-tier", "global", "gtm", "pair"]
    );
    assert_eq!(
        workload_pins.keys().map(String::as_str).collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
    for revision in workload_pins.values() {
        assert_eq!(*revision, vec![revision[0]; 4]);
    }
    assert_ne!(workload_pins["1"][0], workload_pins["2"][0]);
    assert_ne!(workload_pins["2"][0], workload_pins["3"][0]);
}

#[test]
fn assignment_sets_ignore_order_and_reject_duplicates() {
    let input = example!("assignment");
    let reordered = input.replace("[east, west]", "[west, east]");
    let duplicates = input.replace("[east, west]", "[east, east]");
    let original = read_stream("a.yaml", input, &[DocumentRole::Assignment; 32]).unwrap();
    let reordered = read_stream("b.yaml", &reordered, &[DocumentRole::Assignment; 32]).unwrap();
    assert!(
        original
            .iter()
            .zip(reordered)
            .all(|(left, right)| left.digest() == right.digest())
    );
    assert!(matches!(
        read_stream("duplicate.yaml", &duplicates, &[DocumentRole::Assignment; 32]),
        Err(DefinitionError::Input { at, reason: "duplicate set element" }) if at.path == "/subjectScope/sites/1"
    ));
}

#[test]
fn borrowed_exports_require_the_exact_owner_and_declared_consumer() {
    use bigip_estate::definitions::ImportMode;

    let mut catalog = Catalog::default();
    let mut grants = BTreeMap::new();
    let mut workload = None;
    for doc in read_stream(
        "roots.yaml",
        example!("portable-roots"),
        &[DocumentRole::Definition; 4],
    )
    .unwrap()
    {
        let grant = DefinitionGrant {
            owner: doc.value()["owner"].as_str().unwrap().into(),
            content: doc.digest(),
        };
        let pin = catalog.insert_definition("example", None, doc).unwrap();
        if pin.id == "support/help" {
            workload = Some(pin.clone());
        }
        grants.insert(pin, grant);
    }
    let assignment = read_stream(
        "assignments.yaml",
        example!("portable-assignments"),
        &[
            DocumentRole::Assignment,
            DocumentRole::Assignment,
            DocumentRole::Assignment,
            DocumentRole::Assignment,
            DocumentRole::Snapshot,
            DocumentRole::ClaimSet,
        ],
    )
    .unwrap()
    .into_iter()
    .nth(3)
    .unwrap();
    let content = assignment.digest();
    let key = catalog.insert_assignment(assignment).unwrap();
    let mut grant = AssignmentGrant {
        assignment: key,
        content,
        definitions: grants,
    };
    let workload = workload.unwrap();
    let import = catalog
        .resolve_import(&workload, "security", &grant)
        .unwrap();
    assert_eq!(import.mode, ImportMode::Borrow);
    assert_eq!(import.pin.id, "security/public-web");
    assert_eq!(import.export["type"], "WafPolicy");
    assert_eq!(import.source.path, "/imports/security");
    grant.definitions.get_mut(&import.pin).unwrap().owner = "support".into();
    assert!(matches!(
        catalog.resolve_import(&workload, "security", &grant),
        Err(DefinitionError::OutsideGrant { at }) if at.path == "/imports/security/pin"
    ));
}
