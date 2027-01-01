// SPDX-License-Identifier: MIT

//! Changes the description of a pool in a transaction.
//!
//! `pool_description /Common/web "new text"` shows the preview; `--apply`
//! commits it, and the readback shows the new description.

#[path = "support/https.rs"]
mod https;

use std::{env, error::Error, process::ExitCode};

use bigip_control::{Call, ObjectRef, Report, Value};

fn run() -> Result<(), Box<dyn Error>> {
    // The user gives the pool and the new text.
    let arguments: Vec<_> = env::args().skip(1).collect();
    let (pool, description, apply) = match arguments.as_slice() {
        [pool, description] => (pool, description, false),
        [pool, description, flag] if flag == "--apply" => (pool, description, true),
        _ => return Err("usage: pool_description POOL DESCRIPTION [--apply]".into()),
    };
    let call = Call::new();
    // Put the new description in the draft of a transaction.
    let device = https::open(None)?.device("site")?;
    let key = ObjectRef::new("ltm/pool", pool);

    let mut tx = device.transaction(None);
    tx.set(
        &key,
        &["description"],
        Value::Text(description.as_str().into()),
    );
    // Read the present state of the pool, and show the preview. The device has no change yet.
    tx.load(&call)?;
    let preview = tx.preview();
    println!("{:#}", preview.to_json());
    // Commit only if the user asks for it. Then read the pool again.
    if apply {
        let outcome = tx.commit(&call)?;
        println!("committed {}", outcome.is_committed());
        let view = device.load(&call, std::slice::from_ref(&key))?;
        if let Some(object) = view.observation(&key) {
            println!(
                "{pool} has description {:?}",
                object.field("description").value()
            );
        }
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
