// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    inventory::View,
    vendor::{
        Agreement, Bundle, Capture, CaptureScope, CapturedObject, Classification, Entry, Form, Gap,
        ProductBuild, VendorError,
    },
};
use bigip_object::{
    FieldState, Kind, ObjectRef, Observation, Origin, Provenance, UnreadReason, Value,
};

const FIELD: &str = "insert-xforwarded-for";

fn fixture_build(build: &str) -> ProductBuild {
    ProductBuild {
        vendor: "f5".into(),
        family: "bigip".into(),
        product: "bigip-ve".into(),
        release: "17.1.3".into(),
        build: build.into(),
        edition: "virtual".into(),
        platform: "ve".into(),
        hotfix: None,
        modules: BTreeMap::from([("ltm".into(), "nominal".into())]),
        packages: BTreeMap::new(),
    }
}

fn scope(build: &str) -> CaptureScope {
    CaptureScope {
        build: fixture_build(build),
        authority: "east-edge".into(),
        member_incarnation: "peer-a#7".into(),
        capture_revision: "capture@13".into(),
        view: View::Running,
        qualified_defaults: BTreeSet::new(),
    }
}

fn key(name: &str) -> ObjectRef {
    ObjectRef::new(Kind::new("ltm/profile/http"), name)
}

fn record(name: &str, value: FieldState) -> CapturedObject {
    let source = Provenance {
        source: "fixture".into(),
        revision: Some(75),
        complete: true,
    };
    let mut observation = Observation::present("east-edge", key(name), source);
    observation.fields.insert(FIELD.into(), value);
    CapturedObject {
        observation,
        parent: None,
        inherited_fields: BTreeSet::new(),
        classification: Classification::Unknown,
    }
}

fn reference(build: &str) -> Bundle {
    Bundle::new(
        fixture_build(build),
        "bundle@3".into(),
        "synthetic-vendor".into(),
        [Entry {
            key: key("/Common/http"),
            form: Form::ShippedInstance,
            facts: BTreeMap::from([(FIELD.into(), FieldState::explicit(false))]),
        }],
    )
    .unwrap()
}

#[test]
fn explicit_and_inherited_values_agree_but_retain_their_sources() {
    let parent = record("/Common/http", FieldState::explicit(false));
    let mut inherited = record("/Commerce/inherited", FieldState::Unset);
    inherited.parent = Some(key("/Common/http"));
    inherited.inherited_fields.insert(FIELD.into());
    let mut explicit = record("/Commerce/explicit", FieldState::explicit(false));
    explicit.parent = Some(key("/Common/http"));
    explicit.inherited_fields.insert(FIELD.into());
    let capture = Capture::new(scope("B1"), [parent, inherited, explicit]).unwrap();
    let bundle = reference("B1");
    let consumed = [FIELD.into()].into();

    let read = |name| {
        bundle
            .compare(&key("/Common/http"), &key(name), &consumed, &capture)
            .unwrap()
    };
    let explicit = read("/Commerce/explicit");
    let inherited = read("/Commerce/inherited");
    assert_eq!(explicit.fields[FIELD].result, Agreement::Match);
    assert_eq!(inherited.fields[FIELD].result, Agreement::Match);
    assert_eq!(
        explicit.fields[FIELD]
            .effective
            .winner
            .as_ref()
            .unwrap()
            .key,
        key("/Commerce/explicit")
    );
    assert_eq!(
        inherited.fields[FIELD]
            .effective
            .winner
            .as_ref()
            .unwrap()
            .key,
        key("/Common/http")
    );
    assert_eq!(
        explicit.fields[FIELD]
            .effective
            .shadowed
            .as_ref()
            .unwrap()
            .key,
        key("/Common/http")
    );
    assert_eq!(inherited.fields[FIELD].effective.inheritance.len(), 2);
}

#[test]
fn a_factory_name_and_equal_fields_cannot_change_a_user_marker() {
    let mut impostor = record("/Common/http", FieldState::explicit(false));
    impostor.classification = Classification::User(impostor.observation.provenance.clone());
    let capture = Capture::new(scope("B1"), [impostor]).unwrap();
    let matching = reference("B1")
        .compare(
            &key("/Common/http"),
            &key("/Common/http"),
            &[FIELD.into()].into(),
            &capture,
        )
        .unwrap();
    assert_eq!(matching.fields[FIELD].result, Agreement::Match);
    assert_eq!(
        matching.classification,
        Classification::User(Provenance {
            source: "fixture".into(),
            revision: Some(75),
            complete: true,
        })
    );
    assert_eq!(
        reference("B2").compare(
            &key("/Common/http"),
            &key("/Common/http"),
            &[FIELD.into()].into(),
            &capture
        ),
        Err(VendorError::BuildMismatch),
    );
}

#[test]
fn partial_or_incompatible_parent_evidence_never_becomes_a_default() {
    let parent = record("/Common/http", FieldState::Unread(UnreadReason::Truncated));
    let mut child = record(
        "/Commerce/explicit",
        FieldState::Known {
            value: Value::Flag(false),
            origin: Origin::Inherited {
                from: key("/Common/http"),
            },
        },
    );
    child.parent = Some(key("/Common/http"));
    child.inherited_fields.insert(FIELD.into());
    let capture = Capture::new(scope("B1"), [parent, child.clone()]).unwrap();
    let bundle = reference("B1");
    let result = bundle
        .compare(
            &key("/Common/http"),
            &key("/Commerce/explicit"),
            &[FIELD.into()].into(),
            &capture,
        )
        .unwrap();
    assert_eq!(
        result.fields[FIELD].result,
        Agreement::Unknown(Gap::UnreadField)
    );
    assert!(result.fields[FIELD].effective.winner.is_none());

    let disagreeing = record("/Common/http", FieldState::explicit(true));
    let capture = Capture::new(scope("B1"), [disagreeing, child]).unwrap();
    let result = bundle
        .compare(
            &key("/Common/http"),
            &key("/Commerce/explicit"),
            &[FIELD.into()].into(),
            &capture,
        )
        .unwrap();
    assert_eq!(
        result.fields[FIELD].result,
        Agreement::Unknown(Gap::ConflictingField)
    );
}

#[test]
fn a_pack_default_requires_exact_field_and_pack_qualification() {
    let object = record("/Common/http", FieldState::default_value(false, "pack@3"));
    let build = scope("B1");
    let capture = Capture::new(build.clone(), [object.clone()]).unwrap();
    assert_eq!(
        capture.effective(&key("/Common/http"), FIELD).gap,
        Some(Gap::UnqualifiedDefault)
    );
    let capture = Capture::new(
        CaptureScope {
            qualified_defaults: [(Kind::new("ltm/profile/http"), FIELD.into(), "pack@3".into())]
                .into(),
            ..build
        },
        [object],
    )
    .unwrap();
    assert_eq!(capture.effective(&key("/Common/http"), FIELD).gap, None);
}
