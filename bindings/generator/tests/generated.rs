// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The generated files in the repository are the files that the generator
//! writes from this catalogue, and the formatter of each language finds them
//! formatted. A test that needs a formatter that is not installed writes why
//! and stops. A formatter of another version fails the test.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

use bigip_control_generator::format::{self, Formatter, Problem};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn generate(language: &str, folder: &Path, flag: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_bigip-control-generate"))
        .args([language, &folder.display().to_string(), flag])
        .output()
        .expect("the generator runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the generator writes UTF-8")
}

/// The generated files of a folder, by their formatter, or `None` if a
/// formatter is not installed.
fn formatters(language: &str, folder: &Path) -> Option<BTreeMap<String, Vec<PathBuf>>> {
    let mut groups = BTreeMap::<String, Vec<PathBuf>>::new();
    for line in generate(language, folder, "--list").lines() {
        let path = PathBuf::from(line);
        if let Some(formatter) = format::of(&path) {
            match formatter.ready() {
                Ok(()) => {}
                Err(Problem::Missing(why)) => {
                    eprintln!("skipped: the {language} files need a formatter: {why}");
                    return None;
                }
                Err(Problem::Version(why)) => panic!("{why}"),
            }
            groups.entry(formatter.name.clone()).or_default().push(path);
        }
    }
    Some(groups)
}

/// Runs the check of a formatter on files, in the folder, so that it finds
/// the configuration of the folder.
fn check_formatted(formatter: &Formatter, folder: &Path, files: &[PathBuf]) {
    let (program, args) = formatter.check.split_first().expect("a check command");
    for part in files.chunks(400) {
        let output = Command::new(program)
            .args(args)
            .args(part)
            .current_dir(folder)
            .output()
            .unwrap_or_else(|error| panic!("{program}: {error}"));
        assert!(
            output.status.success() && output.stdout.is_empty(),
            "{} finds files that are not formatted in {}:\n{}{}",
            formatter.name,
            folder.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn check(language: &str, folder: &str) {
    let folder = Path::new(ROOT).join(folder);
    let folder = folder.canonicalize().unwrap_or(folder);
    let Some(groups) = formatters(language, &folder) else {
        return;
    };
    generate(language, &folder, "--check");
    for (name, files) in &groups {
        let formatter = format::named(name).expect("a formatter of the manifest");
        check_formatted(formatter, &folder, files);
    }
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
fn the_js_documents_are_current() {
    check("js-documents", "bindings/js/document");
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
