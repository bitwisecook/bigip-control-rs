// SPDX-License-Identifier: MIT

//! Shows the address, the pool and the iRules of a virtual server.

use std::{env, error::Error};

use bigip_object::{FieldState, ObjectRef, Value};

#[path = "support/https.rs"]
mod https;

fn main() -> Result<(), Box<dyn Error>> {
    // Load one virtual server from the device that the environment names.
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified virtual server path")?;
    let key = ObjectRef::new("ltm/virtual", &path);
    let view = https::load(&key)?;
    let server = view.observation(&key).ok_or("the server was not read")?;
    // The address, the route domain and the port are separate values.
    let FieldState::Known {
        value: Value::Endpoint(listener),
        ..
    } = server.field("destination")
    else {
        return Err(format!("the destination of {path} is not known").into());
    };
    // The device can give a rule without its folder. Then the list is unread.
    let rules = match server.field("rules") {
        FieldState::Known {
            value: Value::List(rules),
            ..
        } => rules,
        FieldState::Unset | FieldState::ExplicitNull => Vec::new(),
        _ => return Err(format!("the iRules of {path} are not known").into()),
    };
    // Show a dash for a value that is not there.
    let or_dash = |value: Option<String>| value.unwrap_or_else(|| "-".into());
    println!(
        "{} {} {} {}",
        listener.address.ip,
        or_dash(listener.address.route_domain.map(|id| id.to_string())),
        listener.port,
        or_dash(server.provenance.revision.map(|number| number.to_string())),
    );
    let pool = server.field("default-pool");
    println!("pool {}", or_dash(pool.value().map(ToString::to_string)));
    for rule in rules {
        println!("rule {rule}");
    }
    Ok(())
}
