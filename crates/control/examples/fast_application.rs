// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Makes an application from a template of FAST, and deploys it with AS3.
//!
//! The program needs a BIG-IP with FAST and AS3, and the account of an
//! administrator. Without `--apply`, it changes no object of the tenant. With
//! `--apply`, it changes the device.
//!
//! ```text
//! cargo run --features document-types --example fast_application -- request.json
//! cargo run --features document-types --example fast_application -- request.json --apply
//! ```
//!
//! This is an example of the file:
//!
//! ```json
//! {"name": "examples/simple_tcp", "parameters": {
//!     "tenant_name": "Shop", "application_name": "web",
//!     "virtual_address": "192.0.2.10", "virtual_port": 80,
//!     "server_addresses": ["198.51.100.10"], "server_port": 80}}
//! ```

#[path = "support/https.rs"]
mod https;

use std::{env, error::Error, process::ExitCode};

use bigip_control::application::as3::Effect;
use bigip_control::application::fast::deployment::RenderRequest;
use bigip_control::{Call, Report};

fn run() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let file = arguments
        .next()
        .ok_or("usage: fast_application REQUEST [--apply]")?;
    let is_apply = arguments.next().as_deref() == Some("--apply");

    // Read the name of the template and its parameters. This step does not use the device.
    // A secret must be a token, for example {"secret": "probe", "version": "1"}.
    let request = RenderRequest::from_json(serde_json::from_slice(&std::fs::read(file)?)?)?;

    // Ask FAST to make the application. FAST does not deploy it.
    // FAST does not get a secret. It gets a marker in the place of each one.
    let call = Call::new();
    let device = https::open(None)?.device("site")?;
    let rendered = device.fast_render(&call, &request)?;
    println!(
        "{} makes /{}/{}",
        rendered.template(),
        rendered.tenant(),
        rendered.application()
    );

    // Make a transaction for the application. This step does not use the device.
    // The owner gets the full partition of the tenant.
    let mut change = device.fast_workload(&rendered, "example-shop", None)?;

    // Compare the application with the device. The other applications of the tenant stay.
    change.compare(&call)?;

    // Show each object that AS3 makes, changes or deletes.
    for review in change.tenant_reviews().values() {
        for object in &review.changes {
            // No comparison shows if a secret is another one,
            // because AS3 encrypts it again for each request.
            let effect = match object.effect {
                _ if object.is_only_secrets() => "can't compare the secret of",
                Effect::Create => "make",
                Effect::Change => "change",
                Effect::Delete => "delete",
            };
            println!("{effect} {} {}", object.kind, object.path);
        }
    }

    // Show the reasons that stop the change, and the steps without an undo.
    // A device that the laboratory did not test gives the code bigip.qualify.capability.
    let preview = change.preview();
    for problem in &preview.blockers {
        println!("stopped: {}: {}", problem.code, problem.message);
    }
    for problem in &preview.irreversible {
        println!("no undo: {}", problem.message);
    }

    // Deploy the application. If the tenant changed after the comparison, the library sends nothing.
    if is_apply {
        let outcome = change.commit(&call)?;
        println!("committed: {}", outcome.is_committed());
    }
    Ok(())
}

fn main() -> ExitCode {
    // A refusal of the device is an error with a code. Show it with all its causes.
    if let Err(error) = run() {
        eprintln!("{}", Report::new(&*error));
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
