// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![cfg(all(not(target_family = "wasm"), feature = "ssh"))]

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use bigip_control::{
    Call, Class, Error,
    credential::Password,
    driver::bash::BashDriver,
    transport::{Carries, Connection, ShellCarrier, TmshCarrier},
};

#[test]
fn the_explicit_route_retains_the_ssh_binding_without_logging_in() -> Result<(), Error> {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let credential = Arc::new(move |_: &Call, _: &str, _: &str| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Password::new("fixture"))
    });
    let ssh = Connection::ssh("bigip.example:2222", "operator", "fixture-known-hosts")?
        .with_credentials(credential);
    let bash = Connection::bash(&ssh)?;
    let tmsh = Connection::tmsh_over_bash(&bash)?;
    assert_eq!(bash.authority(), ssh.authority());
    assert_eq!(tmsh.authority(), ssh.authority());
    assert_eq!(tmsh.account(), Some("operator"));
    assert!(matches!(bash.carries(), Carries::Shell));
    assert!(matches!(tmsh.carries(), Carries::Tmsh));
    assert!(TmshCarrier::protects_input(&tmsh));
    assert!(ShellCarrier::protects_stdin(&bash));
    assert!(bash.ssh_carrier().is_none());
    assert!(tmsh.ssh_carrier().is_none());

    let rebound = tmsh.with_account("other");
    assert_eq!(rebound.account(), Some("other"));
    assert_eq!(rebound.kind(), "tmsh over Bash");
    assert!(rebound.ssh_carrier().is_none());

    let driver = BashDriver::new(&bash)?;
    assert_eq!(driver.tmsh()?.carrier().account(), Some("operator"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn the_explicit_route_refuses_other_transport_ancestry() {
    let file = Connection::bytes("fixture", vec![]);
    let error = Connection::tmsh_over_bash(&file).unwrap_err();
    assert_eq!(error.problem().class, Class::Unsupported);
    assert_eq!(error.problem().code, "bigip.connection.carrier");
}
