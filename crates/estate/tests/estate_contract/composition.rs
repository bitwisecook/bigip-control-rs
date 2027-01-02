// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::contracts::{
    Binding, Contract, ContractError, Disposition, Method, Operation, OperationKey, ReadRequest,
    Registry, Shape, ValueType,
};
use serde_json::json;

#[test]
fn an_expression_cannot_request_a_mutation_through_a_provider() {
    let contract = "company/dns@1";
    let operation = OperationKey {
        contract: contract.into(),
        operation: "apply".into(),
    };
    let mut registry = Registry::default();
    let method = |method| Operation {
        method,
        request: ValueType::Text,
        response: ValueType::Boolean,
    };
    registry
        .register(
            contract,
            Contract {
                shape: Shape::Change,
                operations: BTreeMap::from([
                    ("apply".into(), method(Method::Apply)),
                    ("inspect".into(), method(Method::Inspect)),
                ]),
            },
        )
        .unwrap();
    let scope = BTreeMap::from([("site".into(), "east".into())]);
    let binding = Binding {
        pin: "company-dns@5".into(),
        purpose: "public-dns".into(),
        source: "dns-east".into(),
        scope: scope.clone(),
        operations: [operation.clone()].into(),
    };
    let request = ReadRequest {
        operation,
        disposition: Disposition::Read,
        purpose: "public-dns",
        scope: &scope,
        query: &json!("shop.example.com"),
    };
    assert!(matches!(
        registry.read(request, &binding),
        Err(ContractError::ReadRequiresMutation)
    ));
}

use bigip_estate::{
    composition::{
        CompositionError, DependencyError, Edit, ExpressionDependencies, Input, Patch, PriorValue,
        Schema, Slot, bind, dependency_order, overlay,
        tls::{
            Behavior, ClientAuthentication, ClientInputs, Identity, KeyFamily, Parent, Protocol,
            Representation, Settings, TlsInputError, client_profile,
        },
    },
    definitions::{Location, Position},
};

fn origin(path: &str) -> Location {
    Location {
        file: "composition.yaml".into(),
        document: 1,
        path: path.into(),
        position: Position { line: 1, column: 1 },
    }
}

#[test]
fn flat_and_fragment_tls_have_equal_behavior_and_distinct_ownership() {
    let names = BTreeSet::from(["shop.example.com".into()]);
    let identities = BTreeSet::from([Identity {
        material_handle: "cert-store/shop@r8".into(),
        names: names.clone(),
        family: KeyFamily::Ec,
        default: true,
    }]);
    let settings = Settings {
        protocols: [Protocol::Tls12, Protocol::Tls13].into(),
        client_authentication: ClientAuthentication::None,
    };
    let parent = Parent {
        projection: "edge/client-tls@6".into(),
        behavior: Behavior {
            settings: settings.clone(),
            cipher_policy: "approved-web@6".into(),
            identities: identities.clone(),
        },
        permits_child_identity: true,
    };
    let flat = client_profile(
        ClientInputs::Parent {
            profile: &parent,
            identities: &identities,
        },
        &names,
    )
    .unwrap();
    let composed = client_profile(
        ClientInputs::Fragments {
            settings: &settings,
            cipher_policy: "approved-web@6",
            identities: &identities,
        },
        &names,
    )
    .unwrap();
    assert_eq!(flat.behavior, composed.behavior);
    assert_eq!(
        flat.representation,
        Representation::Borrow("edge/client-tls@6".into())
    );
    assert_eq!(composed.representation, Representation::Owned);

    let rotated = [Identity {
        material_handle: "cert-store/shop@r9".into(),
        names: names.clone(),
        family: KeyFamily::Ec,
        default: true,
    }]
    .into();
    let child = client_profile(
        ClientInputs::Parent {
            profile: &parent,
            identities: &rotated,
        },
        &names,
    )
    .unwrap();
    assert_eq!(
        child.representation,
        Representation::ChildOf("edge/client-tls@6".into())
    );
    assert_eq!(child.behavior.identities, rotated);
    assert_eq!(parent.behavior.identities, identities);
    let sealed = Parent {
        permits_child_identity: false,
        ..parent
    };
    assert_eq!(
        client_profile(
            ClientInputs::Parent {
                profile: &sealed,
                identities: &rotated
            },
            &names
        ),
        Err(TlsInputError::ChildNotPermitted),
    );
}

#[test]
fn monitor_overlay_needs_delegation_and_exact_predecessor() {
    let base_path = origin("/monitor/base/path");
    let schema = Schema {
        pin: "https-monitor@1".into(),
        slots: BTreeMap::from([
            (
                "path".into(),
                Slot {
                    kind: ValueType::Text,
                    required: true,
                    default: Some(Input {
                        value: json!("/health"),
                        source: base_path.clone(),
                        writer: "platform".into(),
                    }),
                    editors: ["commerce".into()].into(),
                },
            ),
            (
                "trust".into(),
                Slot {
                    kind: ValueType::Text,
                    required: true,
                    default: None,
                    editors: [].into(),
                },
            ),
        ]),
    };
    let base = bind(
        &schema,
        BTreeMap::from([(
            "trust".into(),
            Input {
                value: json!("shared-trust@5"),
                source: origin("/monitor/base/trust"),
                writer: "security".into(),
            },
        )]),
    )
    .unwrap();
    let patch = Patch {
        slot: "path".into(),
        writer: "commerce".into(),
        source: origin("/monitor/overrides/0"),
        edit: Edit::Set(json!("/readyz")),
        expected: PriorValue::Value(json!("/health")),
        after: None,
    };
    let updated = overlay(&base, std::slice::from_ref(&patch)).unwrap();
    assert_eq!(base.field("path").unwrap().value, "/health");
    assert_eq!(updated.field("path").unwrap().value, "/readyz");
    assert_eq!(updated.edits("path"), std::slice::from_ref(&patch.source));
    assert_eq!(updated.field("trust").unwrap().value, "shared-trust@5");
    let second = Patch {
        slot: "path".into(),
        writer: "commerce".into(),
        source: origin("/monitor/overrides/1"),
        edit: Edit::Set(json!("/valid")),
        expected: PriorValue::Value(json!("/readyz")),
        after: None,
    };
    assert!(matches!(
        overlay(&updated, &[second]),
        Err(CompositionError::Conflict { prior: Some(prior), .. }) if *prior == patch.source
    ));
    let denied = Patch {
        slot: "trust".into(),
        edit: Edit::Clear,
        ..patch
    };
    assert!(matches!(
        overlay(&updated, &[denied]),
        Err(CompositionError::Denied { slot, .. }) if slot == "trust"
    ));
}

#[test]
fn expression_order_reports_the_complete_reachable_cycle() {
    let input = |key, dep: &str| ExpressionDependencies {
        source: origin(key),
        local_values: [dep.into()].into(),
    };
    let graph = BTreeMap::from([
        ("settings".into(), input("/values/settings", "names")),
        ("names".into(), input("/values/names", "policy")),
        ("policy".into(), input("/values/policy", "settings")),
        (
            "independent".into(),
            ExpressionDependencies {
                source: origin("/values/independent"),
                local_values: [].into(),
            },
        ),
    ]);
    assert_eq!(
        dependency_order(&graph, &["independent".into()].into(), 5),
        Ok(vec!["independent"])
    );
    assert_eq!(
        dependency_order(&graph, &["settings".into()].into(), 5),
        Err(DependencyError::Cycle {
            path: vec![
                ("settings".into(), origin("/values/settings")),
                ("names".into(), origin("/values/names")),
                ("policy".into(), origin("/values/policy")),
                ("settings".into(), origin("/values/settings")),
            ]
        }),
    );
}

#[test]
fn the_same_contract_checks_reader_queries_and_supplied_payloads() {
    let operation = OperationKey {
        contract: "company/inventory@1".into(),
        operation: "get".into(),
    };
    let mut registry = Registry::default();
    registry
        .register(
            &operation.contract,
            Contract {
                shape: Shape::Read,
                operations: BTreeMap::from([(
                    "get".into(),
                    Operation {
                        method: Method::Read,
                        request: ValueType::Text,
                        response: ValueType::Unsigned { min: 1, max: 65535 },
                    },
                )]),
            },
        )
        .unwrap();
    let east = BTreeMap::from([("site".into(), "east".into())]);
    let west = BTreeMap::from([("site".into(), "west".into())]);
    let binding = Binding {
        pin: "east@53".into(),
        source: "directory-east".into(),
        purpose: "origin-port".into(),
        scope: east.clone(),
        operations: [operation.clone()].into(),
    };
    let request = |scope, query| ReadRequest {
        operation: operation.clone(),
        disposition: Disposition::Pinned,
        purpose: "origin-port",
        scope,
        query,
    };
    let query = json!("commerce/shop");
    let question = registry.read(request(&east, &query), &binding).unwrap();
    assert_eq!(question.operation(), &operation);
    assert_eq!(question.disposition(), Disposition::Pinned);
    assert_eq!(question.check_answer(&json!(443)), Ok(()));
    assert!(matches!(question.check_answer(&json!("443")), Err(error) if error.path.is_empty()));
    assert!(matches!(
        registry.read(request(&west, &query), &binding),
        Err(ContractError::OutsideBinding)
    ));
    assert!(matches!(
        registry.read(request(&east, &json!(443)), &binding),
        Err(ContractError::Type(_))
    ));
}
