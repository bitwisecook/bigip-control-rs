// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Gives the tests a `cfg` for each fixture capability that the caller turns
//! on, so that Cargo reports a test without its capability as ignored.
//! `tools/test-overlay-fixtures.sh` sets the variables and the overlay.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    for (variable, name) in [
        (
            "BIGIP_CONFIG_SYNC_FIXTURE_CAPABILITY",
            "fixture_config_sync",
        ),
        (
            "BIGIP_DEFERRED_SWITCH_FIXTURE_CAPABILITY",
            "fixture_deferred_switch",
        ),
        (
            "BIGIP_DEFERRED_INVERSE_FIXTURE_CAPABILITY",
            "fixture_deferred_inverse",
        ),
        (
            "BIGIP_INDEPENDENT_INVERSE_FIXTURE_CAPABILITY",
            "fixture_independent_inverse",
        ),
        ("BIGIP_DO_FIXTURE_CAPABILITY", "fixture_do"),
    ] {
        println!("cargo::rustc-check-cfg=cfg({name})");
        println!("cargo::rerun-if-env-changed={variable}");
        if std::env::var_os(variable).is_some() {
            println!("cargo::rustc-cfg={name}");
        }
    }
}
