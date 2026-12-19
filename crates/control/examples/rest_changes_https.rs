// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Sends each kind of change to each route of a fixture on this computer.

use std::{env, error::Error, io};

use bigip_control::{
    api::{Api, Change},
    http::HeaderMap,
    routes::RouteCatalogue,
    transport::{Access, Authentication, Client, Error as TransportError, Options},
};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let authority = format!("127.0.0.1:{}", env::var("BIGIP_REST_FIXTURE_PORT")?);
    let client = |access| {
        let options = Options {
            access,
            verify_tls: false,
            ..Options::default()
        };
        let user = Authentication::Basic {
            user: "reader",
            password: "fixture",
        };
        Client::new(&authority, user, &options)
    };
    let writer = Api::new(client(Access::ReadWrite)?);
    let reader = Api::new(client(Options::default().access)?);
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
        let endpoint = RouteCatalogue::v21()
            .endpoint(template)
            .ok_or("unknown route template")?
            .bind(&fields.collect::<Vec<_>>())?;
        let payload = json!({"description": template});
        for change in [
            Change::Create(&payload),
            Change::Modify(&payload),
            Change::Replace(&payload),
            Change::Delete,
        ] {
            let answer = writer.change(&endpoint, change, HeaderMap::new())?;
            let deletes = matches!(change, Change::Delete);
            if answer.body().is_null() != deletes || (!deletes && *answer.body() != payload) {
                return Err(format!("{template}: unexpected answer to {change:?}").into());
            }
            match reader.change(&endpoint, change, HeaderMap::new()) {
                Err(bigip_control::api::Error::Transport(TransportError::MutationDisabled)) => {}
                other => return Err(format!("{template}: the reader sent {other:?}").into()),
            }
        }
        println!("{template}");
    }
    Ok(())
}
