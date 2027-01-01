// SPDX-License-Identifier: MIT

//! Declares an application through the Declarative API, in a transaction.
//!
//! `declared /Common/shop` shows the preview; `--apply` commits it.

#[path = "support/https.rs"]
mod https;

use std::{env, error::Error, process::ExitCode};

use bigip_control::application::declared::Declaration;
use bigip_control::{Call, Report};
use serde_json::json;

fn run() -> Result<(), Box<dyn Error>> {
    // The path has the partition and the name of the application.
    let mut arguments = env::args().skip(1);
    let application = arguments
        .next()
        .ok_or("supply the path of the application, such as /Common/shop")?;
    let (partition, name) = application
        .strip_prefix('/')
        .and_then(|path| path.split_once('/'))
        .ok_or("the path of an application is /partition/name")?;
    // The declaration names each object that the application needs. Here it is one pool.
    let declaration = json!({"name": name, "partition": partition, "resources": [
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "description": "after",
                                               "members": [{"name": "192.0.2.10:80"}]}}
    ]});
    let declaration = Declaration::parse(&declaration.to_string())?;

    let call = Call::new();
    // Connect to the device, and put the whole declaration in one transaction.
    let device = https::open(None)?.device("site")?;
    let mut tx = device.declared_workload(&declaration, "example-shop", None)?;
    tx.load(&call)?;
    // The preview shows each write. The device has no change yet.
    let preview = tx.preview();
    println!("{:#}", preview.to_json());
    // Commit only if the user asks for it.
    if arguments.next().as_deref() == Some("--apply") {
        let outcome = tx.commit(&call)?;
        println!("committed {}", outcome.is_committed());
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{}", Report::new(&*error));
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
