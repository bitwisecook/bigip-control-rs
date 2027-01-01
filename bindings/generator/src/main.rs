// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes the generated classes of a language from the compiled catalogue.
//!
//! ```text
//! bigip-control-generate <language> <folder> [--check | --list]
//! bigip-control-generate <language>-documents <folder> [--check | --list]
//! bigip-control-generate ansible <collection> [--check | --list]
//! bigip-control-generate terraform <provider> [--check | --list]
//! ```
//!
//! It gives each file to the formatter of its language, as
//! `bindings/generator/formatters.toml` tells. With `--check`, it writes
//! nothing, and fails if a file in the folder is not the file that it would
//! write. With `--list`, it writes nothing, and gives the path of each file
//! that it would write.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use bigip_control_generator::{Interface, Language};

mod c;
mod c_documents;
mod cpp;
mod cpp_documents;
mod go;
mod go_documents;
mod java;
mod java_documents;
mod js;
mod js_components;
mod js_documents;
mod kotlin;
mod kotlin_documents;
mod python;
mod python_documents;
mod ruby;
mod ruby_documents;
mod rust;
mod swift;
mod swift_documents;
mod tcl;
mod tcl_documents;

// The host generators, which write into the repository of each host.
mod ansible;
mod hosts;
mod terraform;

/// The files of one language: the path in the folder, and the text.
type Files = BTreeMap<PathBuf, String>;

fn files(language: Language, interface: &Interface) -> Files {
    match language {
        Language::Python => python::files(interface),
        Language::Rust => rust::files(interface),
        Language::Go => go::files(interface),
        Language::Java => java::files(interface),
        Language::Kotlin => kotlin::files(interface),
        Language::JavaScript => js::files(interface),
        Language::Ruby => ruby::files(interface),
        Language::C => c::files(interface),
        Language::Cpp => cpp::files(interface),
        Language::Swift => swift::files(interface),
        Language::Tcl => tcl::files(interface),
    }
}

/// The classes of the documents of the engines.
fn documents(language: Language, interface: &Interface) -> Result<Files, String> {
    Ok(match language {
        Language::JavaScript => js_documents::files(interface),
        Language::Python => python_documents::files(interface),
        Language::C => c_documents::files(),
        Language::Cpp => cpp_documents::files(interface),
        Language::Go => go_documents::files(interface),
        Language::Java => java_documents::files(interface),
        Language::Kotlin => kotlin_documents::files(interface),
        Language::Ruby => ruby_documents::files(interface),
        Language::Swift => swift_documents::files(interface),
        Language::Tcl => tcl_documents::files(),
        Language::Rust => return Err(format!("no documents for {}", language.as_str())),
    })
}

fn run(args: &[String]) -> Result<String, String> {
    let (language, folder, flag) = match args {
        [language, folder] => (language, folder, None),
        [language, folder, flag] if flag == "--check" || flag == "--list" => {
            (language, folder, Some(flag.as_str()))
        }
        _ => {
            return Err(
                "usage: bigip-control-generate <language> <folder> [--check | --list]".into(),
            );
        }
    };
    let check = flag == Some("--check");
    let interface = Interface::built().map_err(|conflict| conflict.to_string())?;
    let (name, mut files) = if language == "ansible" {
        ("ansible", ansible::files(&Interface::without_blocks())?)
    } else if language == "terraform" {
        ("terraform", terraform::files(&Interface::without_blocks())?)
    } else if let Some(name) = language.strip_suffix("-documents") {
        let of = Language::of(name).ok_or_else(|| format!("no language {name}"))?;
        (language.as_str(), documents(of, &interface)?)
    } else {
        let language = Language::of(language).ok_or_else(|| format!("no language {language}"))?;
        (language.as_str(), files(language, &interface))
    };
    let folder = Path::new(folder);
    if flag == Some("--list") {
        let paths: Vec<String> = files
            .keys()
            .map(|path| folder.join(path).display().to_string())
            .collect();
        return Ok(paths.join("\n"));
    }
    bigip_control_generator::format::format(&mut files, folder)?;
    let mut stale = Vec::new();
    for (path, text) in &files {
        let target = folder.join(path);
        if fs::read_to_string(&target).ok().as_deref() == Some(text.as_str()) {
            continue;
        }
        if check {
            stale.push(target.display().to_string());
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            fs::write(&target, text).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    if !stale.is_empty() {
        return Err(format!(
            "these files are not the generated files; run bigip-control-generate {} {}:\n{}",
            name,
            folder.display(),
            stale.join("\n")
        ));
    }
    Ok(format!(
        "{}: {} files for {} kinds",
        name,
        files.len(),
        interface.len()
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
