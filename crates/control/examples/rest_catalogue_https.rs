// SPDX-License-Identifier: MIT

//! Sends each read request of a list to a test server on this computer, and examines the reply.
//! The list comes on the standard input.

use std::{env, error::Error, io};

use bigip_control::{
    Call,
    driver::rest::{
        Credentials, RestDriver, Session,
        routes::{InspectMethod, RouteCatalogue},
    },
    transport::https::{Https, Options},
};

fn main() -> Result<(), Box<dyn Error>> {
    // Connect to the test server. Its certificate is not from a public authority, so this test
    // does not verify it.
    let catalogue = RouteCatalogue::v21();
    let port: u16 = env::var("BIGIP_REST_FIXTURE_PORT")?.parse()?;
    let https = Https::new(
        &format!("127.0.0.1:{port}"),
        &Options {
            verify_tls: false,
            ..Options::default()
        },
    )?;
    let driver = RestDriver::new(Session::new(
        https,
        Credentials::Basic {
            user: "reader".into(),
            password: "fixture".into(),
        },
    ));
    let call = Call::new();
    // Each line of the input is one row of tab-separated values, without quotes.
    let mut rows = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .has_headers(false)
        .quoting(false)
        .flexible(true)
        .from_reader(io::stdin());
    for row in rows.records() {
        let row = row?;
        let mut fields = row.iter();
        let probe = fields.next().ok_or("missing fixture probe")?;
        let verb = fields.next().ok_or("missing method")?;
        // Find the route, and fill in its parameters. The library encodes the query.
        let method: InspectMethod = verb.parse()?;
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
        // The reply keeps its exact bytes, also when they are not text. It also keeps a header
        // that is there two times.
        let response = driver.inspect_endpoint(&call, &bound, method)?;
        let head = matches!(method, InspectMethod::Head);
        let body: &[u8] = if head { b"" } else { b" \x00\xff\n" };
        if response.status != if head { 403 } else { 200 }
            || response.body != body
            || !response
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("x-fixture"))
                .map(|(_, value)| value.as_str())
                .eq(["first", "second"])
        {
            return Err(format!("{verb} {template}: unexpected response").into());
        }
        println!("{probe}");
    }
    Ok(())
}
