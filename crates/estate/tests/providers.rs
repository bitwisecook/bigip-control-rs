// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::{Estate, Functions, ProviderKind};

#[test]
fn providers_share_the_estate_text_and_resolve_scope() {
    let source = r"
estate shops
site east -labels {user reader}
device edge -site east
device directory -kind identity -site east
group edges -members {edge}
provider addresses -kind ipam -site east -endpoint ipam.example.test -used-by {edges}
provider directory-auth -kind active-directory -on {directory} -used-by {edges}
provider login -kind oidc -endpoint https://login.example.test -used-by {edge}
";
    let estate = Estate::from_text(source, &Functions::new()).unwrap();
    let rendered = estate.to_text().unwrap();
    let restored = Estate::from_text(&rendered, &Functions::new()).unwrap();
    let snapshot = restored.snapshot([]).unwrap();

    let providers = snapshot.providers();
    assert_eq!(
        providers[0].kind.as_ref().and_then(|kind| kind.value()),
        Some(&ProviderKind::Ipam)
    );
    assert_eq!(providers[1].name, "directory-auth");
    assert_eq!(providers[2].name, "login");
    assert_eq!(snapshot.devices("edges"), ["edge"]);
    let labels = snapshot.configured_devices()[0].labels.as_ref().unwrap();
    assert_eq!(labels.value().unwrap()["user"], "reader");
}

#[test]
fn rejects_an_unknown_provider_consumer() {
    let estate = Estate::from_text(
        "provider login -kind saml -endpoint idp.example.test -used-by {missing}",
        &Functions::new(),
    )
    .unwrap();
    assert!(
        estate
            .snapshot([])
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
}
