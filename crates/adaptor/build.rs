// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Compiles every part of the catalogue into one file: the model and tmsh
//! packs of bigip-catalogue, and the inputs in `catalogue/` of this
//! repository.
//!
//! A private build also reads the private packs in the folder that
//! `BIGIP_PRIVATE_CATALOGUE` names, with their own `catalogue.toml`. The
//! public build never reads one: without the variable, nothing outside this
//! repository and bigip-catalogue goes in.

use std::path::{Path, PathBuf};

fn inputs_of(root: &Path) -> Vec<bigip_catalogue::Input> {
    let manifest = root.join("catalogue.toml");
    println!("cargo::rerun-if-changed={}", manifest.display());
    let text = std::fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("{} is not readable: {error}", manifest.display()));
    bigip_catalogue::manifest_inputs(&text, |path| {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
        std::fs::read(root.join(path))
    })
    .unwrap_or_else(|error| panic!("{error}"))
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../catalogue");
    let mut public = bigip_catalogue::own_inputs();
    public.extend(inputs_of(&root));
    println!("cargo::rerun-if-env-changed=BIGIP_PRIVATE_CATALOGUE");
    let catalogue = match std::env::var_os("BIGIP_PRIVATE_CATALOGUE") {
        Some(folder) => bigip_catalogue::compile_private(&public, &inputs_of(Path::new(&folder))),
        None => bigip_catalogue::compile(&public),
    }
    .unwrap_or_else(|error| panic!("the catalogue does not compile: {error}"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("bigip.catalogue"), catalogue.to_text())
        .expect("the build can write OUT_DIR");
    println!(
        "cargo::rustc-env=BIGIP_CATALOGUE_DIGEST=sha256:{}",
        catalogue.digest()
    );
    println!("cargo::rerun-if-changed=build.rs");
}
