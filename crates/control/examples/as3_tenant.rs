// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shows what AS3 changes for one tenant, and deploys the tenant.
//!
//! The program needs a BIG-IP with AS3 and the account of an administrator.
//! Without `--apply`, it changes no object of the tenant. With `--apply`, it
//! changes the device.
//!
//! ```text
//! cargo run --features document-types --example as3_tenant -- declaration.json Shop
//! cargo run --features document-types --example as3_tenant -- declaration.json Shop --apply
//! ```

#[path = "support/https.rs"]
mod https;

use std::{env, error::Error, process::ExitCode};

use bigip_control::application::as3::{Declaration, Effect};
use bigip_control::{Call, Report};

fn run() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let usage = "usage: as3_tenant DECLARATION TENANT [--apply]";
    let (file, tenant) = (
        arguments.next().ok_or(usage)?,
        arguments.next().ok_or(usage)?,
    );
    let is_apply = arguments.next().as_deref() == Some("--apply");

    // Read the declaration from the file. This step does not use the device.
    // A secret must be a token, for example {"secret": "probe", "version": "1"}.
    let declaration = Declaration::from_json(serde_json::from_slice(&std::fs::read(file)?)?)?;

    // Make a transaction for one tenant. AS3 owns the full partition of the tenant.
    // The owner is the name of your application. No other owner can change the partition after this.
    let call = Call::new();
    let device = https::open(None)?.device("site")?;
    let mut change = device.as3_workload(&declaration, &tenant, "example-shop", None)?;

    // Compare the declaration with the device. AS3 changes no object of the tenant.
    // AS3 keeps a record of the comparison, so the account must have permission to change the device.
    change.compare(&call)?;

    // Show each object that AS3 makes, changes or deletes.
    // AS3 deletes an object that is in the partition and not in the declaration.
    for review in change.tenant_reviews().values() {
        println!("AS3 {}", review.version);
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

    // Show the reasons that stop the change, the steps without an undo, and the warnings.
    // A device that the laboratory did not test gives the code bigip.qualify.capability.
    let preview = change.preview();
    for problem in &preview.blockers {
        println!("stopped: {}: {}", problem.code, problem.message);
    }
    for problem in &preview.irreversible {
        println!("no undo: {}", problem.message);
    }
    for problem in &preview.warnings {
        println!("warning: {}", problem.message);
    }

    // Deploy the tenant. The library compares the stored declaration again before the request.
    // A change of a different program after the preview gives an error, and the device stays the same.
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
