// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes the generated classes of a language from the compiled catalogue.
//!
//! ```text
//! bigip-control-generate <language> <folder> [--check]
//! ```
//!
//! With `--check`, it writes nothing, and fails if a file in the folder is not
//! the file that it would write.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use bigip_control_interface::{Interface, Language};

mod python;

/// The files of one language: the path in the folder, and the text.
type Files = BTreeMap<PathBuf, String>;

fn files(language: Language, interface: &Interface) -> Option<Files> {
    match language {
        Language::Python => Some(python::files(interface)),
        _ => None,
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let (language, folder, check) = match args {
        [language, folder] => (language, folder, false),
        [language, folder, flag] if flag == "--check" => (language, folder, true),
        _ => {
            return Err("usage: bigip-control-generate <language> <folder> [--check]".into());
        }
    };
    let language = Language::of(language).ok_or_else(|| format!("no language {language}"))?;
    let interface = Interface::built().map_err(|conflict| conflict.to_string())?;
    let files = files(language, &interface)
        .ok_or_else(|| format!("no generator for {} yet", language.as_str()))?;
    let folder = Path::new(folder);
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
            language.as_str(),
            folder.display(),
            stale.join("\n")
        ));
    }
    Ok(format!(
        "{}: {} files for {} kinds",
        language.as_str(),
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
