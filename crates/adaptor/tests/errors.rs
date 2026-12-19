// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The error part of the catalogue agrees with the code: the retry class of
//! each native step, the class of each HTTP status, and the form of each
//! error code.

use std::collections::BTreeMap;

use bigip_adaptor::catalogue;
use bigip_call::{Class, RetryClass, Step};
use bigip_object::catalogue::Part;

fn steps() -> Vec<Step> {
    [
        bigip_driver_rest::steps::ALL,
        bigip_driver_tmsh::steps::ALL,
        bigip_driver_waf::steps::ALL,
        bigip_driver_tmctl::steps::ALL,
        bigip_driver_declared::steps::ALL,
        bigip_driver_gui::steps::ALL,
        bigip_transport_shell_rest::steps::ALL,
        bigip_adaptor::steps::ALL,
    ]
    .concat()
}

#[test]
fn each_step_has_the_retry_class_of_the_catalogue() {
    let listed: BTreeMap<&str, RetryClass> = catalogue()
        .records_of(Part::Errors, "retry")
        .map(|r| {
            let class = r.get("class").and_then(RetryClass::parse);
            (
                &*r.id,
                class.unwrap_or_else(|| panic!("{} has no retry class", r.id)),
            )
        })
        .collect();
    let code: BTreeMap<&str, RetryClass> = steps().iter().map(|s| (s.id, s.class)).collect();
    assert_eq!(code.len(), steps().len(), "each step ID is used one time");
    assert_eq!(code, listed);
    // A commit, a submit and a task start are never sent again after a
    // possible delivery.
    for id in [
        "rest:transaction-commit",
        "tmsh:transaction",
        "adaptor:waf-task",
    ] {
        assert_eq!(listed[id], RetryClass::Once, "{id}");
    }
}

#[test]
fn each_status_has_the_class_and_the_delivery_of_the_catalogue() {
    let mut count = 0;
    for record in catalogue().records_of(Part::Errors, "status") {
        let (driver, status) = record.id.split_once(':').expect("driver:status");
        let status: u16 = match status {
            "5xx" => 500,
            "other" => 400,
            number => number.parse().expect("a status"),
        };
        let problem = match driver {
            "rest" => bigip_driver_rest::native_error(status, b"{}", RetryClass::Once),
            "waf" => bigip_driver_waf::native_error(status, b"{}", RetryClass::Once),
            other => panic!("no driver {other}"),
        };
        assert_eq!(
            Some(problem.class.as_str()),
            record.get("class"),
            "{}",
            record.id
        );
        assert_eq!(
            Some(problem.delivery.as_str()),
            record.get("delivery"),
            "{}",
            record.id
        );
        count += 1;
    }
    assert_eq!(count, 20);
}

#[test]
fn each_code_has_a_class_and_an_advice() {
    let advice = [
        "never",
        "refresh",
        "after-delay",
        "inspect-attempt",
        "operator-action",
    ];
    let codes: Vec<_> = catalogue().records_of(Part::Errors, "code").collect();
    assert!(codes.len() > 200);
    for record in codes {
        assert!(record.id.starts_with("bigip."), "{}", record.id);
        let class = record.get("class").unwrap_or_default();
        assert!(
            class == "any" || Class::parse(class) != Class::Unknown,
            "{}: {class}",
            record.id
        );
        assert!(
            advice.contains(&record.get("advice").unwrap_or_default()),
            "{}",
            record.id
        );
    }
    let held = catalogue()
        .records_of(Part::Errors, "code")
        .find(|r| &*r.id == "bigip.lock.held")
        .expect("bigip.lock.held");
    assert_eq!(held.get("class"), Some("conflict"));
}

#[test]
fn a_native_message_id_gets_the_code_of_the_catalogue() {
    let codes: Vec<String> = catalogue()
        .records_of(Part::Errors, "code")
        .map(|r| r.id.to_string())
        .collect();
    // A public build has no message records; a private build has them.
    let messages: Vec<_> = catalogue().records_of(Part::Errors, "message").collect();
    assert_eq!(
        messages.is_empty(),
        option_env!("BIGIP_PRIVATE_CATALOGUE").is_none(),
        "message records only in a private build"
    );
    for record in messages {
        let code = record.get("code").expect("a code");
        assert!(codes.iter().any(|c| c == code), "{code} is not a code");
        let mut problem = bigip_driver_rest::native_error(
            400,
            format!(r#"{{"message":"{}:3: text"}}"#, record.id).as_bytes(),
            RetryClass::Once,
        );
        bigip_adaptor::classify(&mut problem);
        assert_eq!(problem.code, code);
        assert_eq!(Some(problem.class.as_str()), record.get("class"));
        assert_eq!(problem.native.status, Some(400), "the native facts stay");
    }
    // Without a record, the class of the status stays.
    let mut problem = bigip_driver_rest::native_error(404, b"{}", RetryClass::Read);
    bigip_adaptor::classify(&mut problem);
    assert_eq!(problem.code, "bigip.rest.404");
}
