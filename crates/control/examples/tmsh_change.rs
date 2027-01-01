// SPDX-License-Identifier: MIT

//! Validates and changes one pool description through the raw tmsh driver.

use std::{env, error::Error, process::ExitCode};

use bigip_conf_tree::{objects::quote, value::ObjectPath};
use bigip_control::{
    Call, Problem,
    driver::{
        rest::RestDriver,
        tmsh::{TmshDriver, query::Query},
    },
    transport::{TmshReadCarrier, TmshRequest, shell_over_rest::ShellOverRest},
};

mod support;

// Reads the description of the pool, and shows it.
fn describe(
    call: &Call,
    carrier: &impl TmshReadCarrier,
    query: &Query,
    pool: &str,
) -> Result<(), Problem> {
    let output = query.run(call, carrier)?;
    if let Some((_, description)) = output
        .entries
        .into_iter()
        .flatten()
        .find_map(|entry| entry.settings().find(|(name, _)| name == "description"))
    {
        println!("{pool} has description {description}");
    }
    Ok(())
}

fn change() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [pool, description] = arguments.as_slice() else {
        return Err("usage: tmsh_change POOL DESCRIPTION".into());
    };
    // The name must have its partition. A new line in the text would start another command, so
    // refuse it.
    let _ = ObjectPath::parse_qualified(pool)?;
    if pool
        .chars()
        .chain(description.chars())
        .any(char::is_control)
    {
        return Err("the pool name and description must each fit on one line".into());
    }
    // Use tmsh through iControl REST, and keep the identity of the device.
    let call = Call::new();
    let rest = RestDriver::new(support::rest_from_env()?);
    let identity = rest.appliance_identity(&call)?;
    let carrier = ShellOverRest::new(rest);
    // Show the description before the change. Then make sure that the same device answers.
    let query = Query::list("ltm pool".parse()?).named(pool);
    describe(&call, &carrier, &query, pool)?;
    carrier.driver().verify_appliance(&call, &identity, pool)?;

    // The library puts quotation marks around the name and the text.
    let command = format!(
        "modify ltm pool {} description {}",
        quote(pool),
        quote(description)
    );
    let driver = TmshDriver::new(carrier);
    // First let the device examine the command. This changes nothing.
    let validate =
        format!("create cli transaction\n{command}\nsubmit cli transaction validate-only\n");
    driver.input(&call, validate, false, bigip_call::RetryClass::Once)?;
    driver
        .carrier()
        .driver()
        .verify_appliance(&call, &identity, pool)?;
    // Now send the command one time. Do not send it again if the reply is lost.
    driver.run(
        &call,
        &TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        },
        bigip_call::RetryClass::Once,
    )?;
    driver
        .carrier()
        .driver()
        .verify_appliance(&call, &identity, pool)?;
    // Show the description after the change.
    describe(&call, driver.carrier(), &query, pool)?;
    driver
        .carrier()
        .driver()
        .verify_appliance(&call, &identity, pool)?;
    Ok(())
}

fn main() -> ExitCode {
    match change() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // The error tells if the command reached the device.
            if let Some(problem) = error.downcast_ref::<Problem>() {
                eprintln!(
                    "{}: {}",
                    problem.delivery.as_str(),
                    problem.native.text.as_deref().unwrap_or(&problem.message)
                );
            } else {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}
