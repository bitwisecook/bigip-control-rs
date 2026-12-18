// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_control::{
    lifecycle::{ObjectId, Observation},
    managed::{Destination, ObjectPath, ReadSession, RestConnection},
};
use serde::Deserialize;
use serde_json::json;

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
    let host = env::var("BIGIP_HOST")?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    let session = ReadSession::open(RestConnection {
        port,
        verify_tls,
        ..RestConnection::new(
            host,
            env::var("BIGIP_USERNAME")?,
            env::var("BIGIP_PASSWORD")?,
        )
    })?;
    let id = ObjectId::new("site", "ltm/virtual", &path.to_string());
    let fields = json!({"destination": null, "pool": null, "rule_paths": null});
    let Observation::Present {
        value, revision, ..
    } = session.observe(None, &id, &fields)?
    else {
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
