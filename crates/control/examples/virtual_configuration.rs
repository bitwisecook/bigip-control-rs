// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_adaptor::{codec::rest::ManagedReads, projection::Projected};
use bigip_conf_tree::value::{Destination, ObjectPath};
use bigip_control::{Call, ObjectId};
use serde::Deserialize;
use serde_json::json;

mod support;

/// The fields of a virtual server that this example reads.
#[derive(Deserialize)]
struct Virtual {
    destination: String,
    pool: Option<String>,
    rule_paths: Vec<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified virtual server path")?;
    let path = ObjectPath::parse_qualified(&path)?;
    let call = Call::new();
    let reader = ManagedReads::connect(&call, support::rest_from_env()?)?;
    let id = ObjectId::new("site", "ltm/virtual", &path.to_string());
    let fields = json!({"destination": null, "pool": null, "rule_paths": null});
    let Projected::Present { value, revision } = reader.observe(&call, None, &id, &fields)? else {
        return Err("virtual configuration could not be established".into());
    };
    let value: Virtual = serde_json::from_value(value)?;
    let endpoint = Destination::parse(&value.destination)?;
    let domain = endpoint
        .route_domain
        .map_or_else(|| "-".into(), |domain| domain.id.to_string());
    let port = if endpoint.port.spelling.is_empty() {
        "-".into()
    } else {
        endpoint.port.port.to_string()
    };
    println!("{} {domain} {port} {revision}", endpoint.address);
    match value.pool {
        Some(pool) => println!("pool {}", path.qualify_reference(&pool)?),
        None => println!("pool -"),
    }
    for rule in value.rule_paths {
        println!("rule {}", path.qualify_reference(&rule)?);
    }
    Ok(())
}
