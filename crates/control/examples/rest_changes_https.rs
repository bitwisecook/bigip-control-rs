// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Sends each kind of change to each route of a fixture on this computer.

use std::{env, error::Error, io};

use bigip_control::{
    Call, RetryClass,
    driver::rest::{Credentials, RestDriver, Session, routes::RouteCatalogue},
    transport::{
        HttpRequest,
        https::{Https, Options},
    },
};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    // Connect to the test server. Its certificate is not from a public authority, so this test
    // does not verify it.
    let port: u16 = env::var("BIGIP_REST_FIXTURE_PORT")?.parse()?;
    let transport = Https::new(
        &format!("127.0.0.1:{port}"),
        &Options {
            verify_tls: false,
            ..Options::default()
        },
    )?;
    let driver = RestDriver::new(Session::new(
        transport,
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
        let template = fields.next().ok_or("missing route template")?;
        // Find the route, and fill in its parameters.
        let endpoint = RouteCatalogue::v21()
            .endpoint(template)
            .ok_or("unknown route template")?
            .bind(&fields.collect::<Vec<_>>())?;
        let payload = json!({"description": template}).to_string();
        // Send each method one time. The server gives back the body that it received.
        for method in ["POST", "PATCH", "PUT", "DELETE"] {
            let request = HttpRequest::new(method, endpoint.as_str());
            let request = if method == "DELETE" {
                request
            } else {
                request.json(&payload)
            };
            let answer = driver.send_raw(&call, &request, RetryClass::Once)?;
            if answer.body != request.body {
                return Err(format!("{method} {template}: unexpected response body").into());
            }
        }
        println!("{template}");
    }
    Ok(())
}
