// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_control::{
    lifecycle::{ObjectId, Observation},
    managed::{ObjectPath, ReadSession, RestConnection},
};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified TCP monitor path")?;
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
    let id = ObjectId::new("site", "ltm/monitor/tcp", &path.to_string());
    let fields = json!({"interval": null, "timeout": null});
    let Observation::Present {
        value, revision, ..
    } = session.observe(None, &id, &fields)?
    else {
        return Err("monitor timing could not be established".into());
    };
    println!("{} {} {revision}", value["interval"], value["timeout"]);
    Ok(())
}
