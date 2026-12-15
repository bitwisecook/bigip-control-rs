// SPDX-License-Identifier: MIT

use std::{env, error::Error, io};

use tcl_bigip_rest::{
    managed::{ReadConnection, ReadSession},
    routes::{InspectMethod, RouteCatalog},
};

fn main() -> Result<(), Box<dyn Error>> {
    let catalogue = RouteCatalog::v21();
    let session = ReadSession::open(ReadConnection::Rest {
        host: "127.0.0.1".into(),
        username: "reader".into(),
        password: "fixture".into(),
        port: env::var("BIGIP_REST_FIXTURE_PORT")?.parse()?,
        verify_tls: false,
        timeout_seconds: 30.0,
        tmsh: false,
    })?;
    for line in io::stdin().lines() {
        let line = line?;
        let mut fields = line.split('\t');
        let probe = fields.next().ok_or("missing fixture probe")?;
        let verb = fields.next().ok_or("missing method")?;
        let method = match verb {
            "GET" => InspectMethod::Get,
            "HEAD" => InspectMethod::Head,
            "OPTIONS" => InspectMethod::Options,
            _ => return Err(format!("invalid inspection method: {verb}").into()),
        };
        let template = fields.next().ok_or("missing route template")?;
        let endpoint = catalogue
            .endpoint(template)
            .ok_or("unknown route template")?;
        let parameters = fields.collect::<Vec<_>>();
        let bound = endpoint.bind(&parameters)?.with_query(&[
            ("$select", "fullPath,generation"),
            ("name", "a & b"),
            ("probe", probe),
        ]);
        let response = session.inspect_endpoint(&bound, method)?;
        let head = matches!(method, InspectMethod::Head);
        let body: &[u8] = if head { b"" } else { b" \x00\xff\n" };
        if response.status() != if head { 403 } else { 200 }
            || response.body() != body
            || !response
                .headers()
                .get_all("x-fixture")
                .iter()
                .eq(["first", "second"])
        {
            return Err(format!("{verb} {template}: unexpected response").into());
        }
        println!("{probe}");
    }
    Ok(())
}
