// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Checks documents of an engine against the types of the catalogue.
//!
//! usage: `check_documents TYPES FILE...`
//!
//! `TYPES` is a file of `catalogue/documents/`, such as `as3.json`.

use std::process::ExitCode;

use bigip_application::document::{Level, Schema, Target};

fn main() -> ExitCode {
    // The types come from the schema that F5 publishes for one version of an engine.
    let mut arguments = std::env::args().skip(1);
    let types = arguments
        .next()
        .and_then(|file| std::fs::read_to_string(file).ok());
    let Some(schema) = types.and_then(|text| Schema::parse(&text).ok()) else {
        println!("usage: check_documents TYPES FILE...");
        return ExitCode::FAILURE;
    };
    println!("types of {} {}", schema.document, schema.version);

    let mut errors = 0;
    for file in arguments {
        // Read one document. A file that is not JSON is an error of the file.
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) => {
                println!("{file}: {error}");
                errors += 1;
                continue;
            }
        };
        let Ok(document) = serde_json::from_str(&text) else {
            println!("{file}: this is not JSON");
            errors += 1;
            continue;
        };

        // A wrong type is an error. An unknown property is only a warning,
        // because a newer engine can have it. No finding shows a value.
        for finding in schema.check(&document) {
            let level = finding.level();
            errors += u32::from(level == Level::Error);
            println!("{file}: {level:?}: {finding}");
        }

        // Follow each link. A link that leads nowhere is usually a wrong name.
        for link in schema.links(&document) {
            match link.target {
                Target::Missing => println!("{file}: {} names nothing", link.path),
                Target::Document {
                    expected: false,
                    path,
                    ..
                } => println!(
                    "{file}: {} names {path}, which has another class",
                    link.path
                ),
                _ => {}
            }
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
