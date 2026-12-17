// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Compiles every part of the catalogue into one file: the model and tmsh
//! packs of bigip-catalogue, and the inputs in `catalogue/` of this
//! repository.

use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../catalogue");
    let manifest = root.join("catalogue.toml");
    let text = std::fs::read_to_string(&manifest).expect("catalogue/catalogue.toml is readable");
    let mut inputs = bigip_catalogue::own_inputs();
    let ours = bigip_catalogue::manifest_inputs(&text, |path| {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
        std::fs::read(root.join(path))
    })
    .unwrap_or_else(|error| panic!("{error}"));
    inputs.extend(ours);
    let catalogue = bigip_catalogue::compile(&inputs)
        .unwrap_or_else(|error| panic!("the catalogue does not compile: {error}"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("bigip.catalogue"), catalogue.to_text())
        .expect("the build can write OUT_DIR");
    println!("cargo::rerun-if-changed={}", manifest.display());
    println!("cargo::rerun-if-changed=build.rs");
}
