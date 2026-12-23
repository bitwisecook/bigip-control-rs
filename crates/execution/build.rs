// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Gives the tests a `cfg` when the caller turns on the fixture capability, so
//! that Cargo reports a test without its capability as ignored.
//! `tools/test-overlay-fixtures.sh` sets the variable and the overlay.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=BIGIP_DEFERRED_SWITCH_FIXTURE_CAPABILITY");
    println!("cargo::rustc-check-cfg=cfg(fixture_deferred_switch)");
    if std::env::var_os("BIGIP_DEFERRED_SWITCH_FIXTURE_CAPABILITY").is_some() {
        println!("cargo::rustc-cfg=fixture_deferred_switch");
    }
}
