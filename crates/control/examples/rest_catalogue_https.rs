// SPDX-License-Identifier: MIT

use std::{env, error::Error, io};

use bigip_control::{
    managed::{ReadSession, RestConnection},
    routes::{InspectMethod, RouteCatalogue},
};

fn main() -> Result<(), Box<dyn Error>> {
    let catalogue = RouteCatalogue::v21();
    let session = ReadSession::open(RestConnection {
        port: env::var("BIGIP_REST_FIXTURE_PORT")?.parse()?,
        verify_tls: false,
        ..RestConnection::new("127.0.0.1", "reader", "fixture")
    })?;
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
