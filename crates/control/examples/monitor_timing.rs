// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_adaptor::{codec::rest::ManagedReads, projection::Projected};
use bigip_conf_tree::value::ObjectPath;
use bigip_control::{Call, ObjectId};
use serde_json::json;

mod support;

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified TCP monitor path")?;
    let path = ObjectPath::parse_qualified(&path)?;
    let call = Call::new();
    let reader = ManagedReads::connect(&call, support::rest_from_env()?)?;
    let id = ObjectId::new("site", "ltm/monitor/tcp", &path.to_string());
    let fields = json!({"interval": null, "timeout": null});
    let Projected::Present { value, revision } = reader.observe(&call, None, &id, &fields)? else {
        return Err("monitor timing could not be established".into());
    };
    println!("{} {} {revision}", value["interval"], value["timeout"]);
    Ok(())
}
