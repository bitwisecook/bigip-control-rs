// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Makes a request for a FAST template, and reads it again.
//!
//! usage: `fast_request`

use std::error::Error;

use bigip_application::fast::{
    Document, FastApplicationDefinition, FastApplicationDefinitionName, SimpleTcpParameters,
};

fn main() -> Result<(), Box<dyn Error>> {
    // Each template of F5 has its own type for its parameters. `new` takes the
    // parameters that the template always needs.
    let parameters = SimpleTcpParameters::new(
        "web",
        vec!["192.0.2.10".into(), "192.0.2.11".into()],
        8080,
        "example",
        "198.51.100.10",
        80,
    );

    // The template and its parameters go together, so a request cannot have the
    // parameters of another template.
    let template = FastApplicationDefinitionName::ExamplesSimpleTcp(parameters);
    let request = FastApplicationDefinition::new(template).to_json();

    // This is the JSON that FAST takes. The parameters can have secrets, but
    // these do not.
    println!("{request:#}");

    // Read a request from JSON. A parameter with a wrong type is an error with
    // the path of the parameter, and never its value.
    let request = FastApplicationDefinition::from_json(&request)?;
    match request.name {
        FastApplicationDefinitionName::ExamplesSimpleTcp(parameters) => {
            println!("the service listens on port {}", parameters.virtual_port);
        }
        // Your own templates have no types here. Their parameters stay as they
        // are, and the debug text does not show them.
        FastApplicationDefinitionName::Other(other) => {
            println!(
                "the template {} has {} parameters",
                other.word,
                other.content.len()
            );
        }
        _ => println!("this is another template of F5"),
    }
    Ok(())
}
