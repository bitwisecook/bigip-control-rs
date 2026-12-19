// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The audit policy of layers.md "The policy": `on-recovery` is the default,
//! and `always` also audits a commit with no failure.

use bigip_control::blocking::{self, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{AuditPolicy, Call, Error, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";

fn change(policy: Option<AuditPolicy>) -> Result<blocking::CommitOutcome, Error> {
    let device = Device::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)]);
    let adaptor = blocking::Adaptor::open(
        [("east-a", RestDriver::new(Connection::exchange(device)))],
        Providers::in_memory(),
    )?;
    let mut tx = adaptor.device("east-a")?.transaction(None);
    if let Some(policy) = policy {
        tx.set_audit(policy);
    }
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    tx.commit(&Call::new())
}

#[test]
fn a_commit_with_no_failure_has_no_audit_by_default() -> Result<(), Error> {
    let outcome = change(None)?;
    assert!(outcome.is_committed());
    assert_eq!(outcome.audit(), None);
    assert_eq!(change(Some(AuditPolicy::OnRecovery))?.audit(), None);
    Ok(())
}

#[test]
fn an_audit_always_reads_the_three_images_after_the_commit() -> Result<(), Error> {
    let outcome = change(Some(AuditPolicy::Always))?;
    assert!(outcome.is_committed());
    let audit = outcome.audit().expect("an audit");
    assert_eq!(audit["verdict"], "committed", "{audit}");
    let fields = audit["fields"].as_array().expect("fields");
    let ratio = fields
        .iter()
        .find(|f| f["path"].as_str().is_some_and(|p| p.ends_with("ratio")))
        .expect("the ratio");
    assert_eq!(ratio["standing"], "after", "{ratio}");
    assert_eq!(AuditPolicy::parse("always"), Some(AuditPolicy::Always));
    assert_eq!(AuditPolicy::parse("never"), None);
    Ok(())
}
