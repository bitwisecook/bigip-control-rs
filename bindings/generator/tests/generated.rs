// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The generated files in the repository are the files that the generator
//! writes from this catalogue.

use std::process::Command;

fn check(language: &str, folder: &str) {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let output = Command::new(env!("CARGO_BIN_EXE_bigip-control-generate"))
        .args([language, &format!("{root}/{folder}"), "--check"])
        .output()
        .expect("the generator runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_python_modules_are_current() {
    check("python", "bindings/python/python/bigip_control/model");
}

#[test]
fn the_js_modules_are_current() {
    check("js", "bindings/js/model");
}

#[test]
fn the_ruby_modules_are_current() {
    check("ruby", "bindings/ruby");
}

#[test]
fn the_rust_modules_are_current() {
    check("rust", "crates/control/src/model");
}

#[test]
fn the_java_classes_are_current() {
    check(
        "java",
        "bindings/java/src/io/github/bitwisecook/bigip/model",
    );
}

#[test]
fn the_kotlin_properties_are_current() {
    check(
        "kotlin",
        "bindings/kotlin/src/io/github/bitwisecook/bigip/kotlin/model",
    );
}

#[test]
fn the_c_headers_are_current() {
    check("c", "bindings/c/bigip/model");
}

#[test]
fn the_cpp_headers_are_current() {
    check("cpp", "bindings/cpp/bigip/model");
}

#[test]
fn the_swift_sources_are_current() {
    check("swift", "bindings/swift/Sources/BigipModel");
}

#[test]
fn the_tcl_data_files_are_current() {
    check("tcl", "bindings/tcl/model");
}
