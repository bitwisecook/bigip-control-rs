// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use tcl_bigip_rest::managed::{ObjectPath, ReadConnection, ReadSession, ltm::LtmRead};

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified TCP monitor path")?;
    let path = ObjectPath::parse_qualified(&path)?;
    let host = env::var("BIGIP_HOST")?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    let session = ReadSession::open(ReadConnection::Rest {
        host,
        username: env::var("BIGIP_USERNAME")?,
        password: env::var("BIGIP_PASSWORD")?,
        port,
        verify_tls,
        timeout_seconds: 30.0,
        tmsh: false,
    })?;
    let LtmRead::Present { value, revision } = session.ltm("site").monitor_timing(&path)? else {
        return Err("monitor timing could not be established".into());
    };
    println!("{} {} {revision}", value.interval, value.timeout);
    Ok(())
}
