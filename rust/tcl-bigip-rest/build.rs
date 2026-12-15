// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{env, fs, path::PathBuf};

fn main() {
    const CATALOGUE: &str = "data/v21-routes.json";
    println!("cargo:rerun-if-changed={CATALOGUE}");
    if !env::var("CARGO_CFG_TARGET_FAMILY")
        .is_ok_and(|families| families.split(',').any(|family| family == "wasm"))
    {
        return;
    }
    let catalogue: serde_json::Value =
        serde_json::from_slice(&fs::read(CATALOGUE).expect("read the v21 REST catalogue"))
            .expect("decode the v21 REST catalogue");
    let mut paths = catalogue["routes"]
        .as_array()
        .expect("catalogue route list")
        .iter()
        .map(|route| route["path"].as_str().expect("catalogue route path"))
        .collect::<Vec<_>>();
    paths.sort_unstable();
    assert!(paths.iter().all(|path| !path.contains(['\n', '\r'])));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("v21-paths.txt"), paths.join("\n")).expect("write compact v21 route index");
}
