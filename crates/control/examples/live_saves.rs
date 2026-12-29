// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A save of named partitions, file transfers and an encrypted UCS over
//! iControl REST, for the account in `BIGIP_USERNAME`. The connection is as in
//! the other examples: `BIGIP_HOST`, `BIGIP_REST_PORT`, `BIGIP_CA_FILE` and `BIGIP_PASSWORD`.
//! `BIGIP_UCS_PASSPHRASE` has the passphrase. No output has a secret.
//!
//! ```text
//! cargo run -p bigip-control --example live_saves -- save PARTITION...
//! cargo run -p bigip-control --example live_saves -- files
//! cargo run -p bigip-control --example live_saves -- ucs NAME.ucs
//! ```

#[path = "support/https.rs"]
mod https;
mod support;

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use bigip_adaptor::access::{Access, AccountRef};
use bigip_control::driver::rest::{Credentials, RestDriver, Session};
use bigip_control::files::artefact::Artefact;
use bigip_control::files::{Area, Bytes, Digest, FileName, FileTransfer};
use bigip_control::secret::{SecretLookup, SecretToken};
use bigip_control::transport::HttpRequest;
use bigip_control::transport::https::{CaCertificates, Https, Options};
use bigip_control::{Call, Problem, RetryClass};
use serde_json::{Value as Json, json};
use support::{error_json, record};

type Rest = Arc<Session<Https>>;

fn problem(problem: &Problem) -> Json {
    json!({"class": problem.class.as_str(), "code": problem.code, "message": problem.message,
           "delivery": format!("{:?}", problem.delivery), "status": problem.native.status})
}

fn session() -> Result<(Rest, Access), Box<dyn Error>> {
    let user = env::var("BIGIP_USERNAME")?;
    let ca = env::var_os("BIGIP_CA_FILE").map(PathBuf::from);
    let options = Options {
        ca: CaCertificates::from_options(ca.as_deref(), None)?,
        ..Options::default()
    };
    let port = env::var("BIGIP_REST_PORT").unwrap_or_else(|_| "443".into());
    let transport = Https::new(&format!("{}:{port}", env::var("BIGIP_HOST")?), &options)?;
    let credentials = Credentials::Basic {
        user: user.clone(),
        password: env::var("BIGIP_PASSWORD")?,
    };
    let rest = Arc::new(Session::new(transport, credentials));
    let account = AccountRef {
        name: user.into(),
        authority: "site".into(),
    };
    let access = Access::read_rest(&Call::new(), &RestDriver::new(rest.clone()), account)?;
    record("roles", json!(format!("{:?}", access.roles)));
    Ok((rest, access))
}

/// Sends the save that the grants of the account give for these partitions.
fn save(names: &[String]) -> Result<(), Box<dyn Error>> {
    if names.is_empty() || names.iter().any(|name| name == "Common") {
        return Err("give the partitions to save, without Common".into());
    }
    let (rest, access) = session()?;
    let names: BTreeSet<Box<str>> = names.iter().map(|name| name.as_str().into()).collect();
    let body = access.grants.rest_save(&names);
    record(
        "save-plan",
        json!({"rest": body, "tmsh": access.grants.save_command(&names)}),
    );
    let Some(body) = body else {
        return Ok(());
    };
    let request = HttpRequest::new("POST", "/mgmt/tm/sys/config").json(&body.to_string());
    let sent = RestDriver::new(rest).send_raw(&Call::new(), &request, RetryClass::Once);
    record(
        "save",
        match &sent {
            Ok(reply) => json!({"status": reply.status}),
            Err(error) => problem(error),
        },
    );
    Ok(())
}

/// Sends a file to each area, reads it back and removes it, over REST.
fn files() -> Result<(), Box<dyn Error>> {
    let call = Call::new();
    let transfer = https::open(None)?.device("site")?.files(&call)?;
    // More than one part of a transfer.
    let bytes: Vec<u8> = (0..3_000_017_u32).map(|i| (i * 31 % 251) as u8).collect();
    let digest = Digest::of(&bytes);
    for (area, name) in [
        ("upload", "live-saves.bin"),
        ("bulk", "live-saves.bin"),
        ("ucs", "live-saves.ucs"),
    ] {
        let (area, name) = (Area::new(area), FileName::new(name)?);
        let mut source = Bytes::new(&bytes);
        let staged = match transfer.upload(&call, &area, &name, &mut source, &digest) {
            Ok(staged) => staged,
            Err(error) => {
                record(area.as_str(), json!({"upload": problem(&error)}));
                continue;
            }
        };
        let read = transfer.download(&call, &staged.file, 1 << 24);
        let read = read.map_or_else(|error| problem(&error), |file| json!(file.digest == digest));
        let removed = transfer.remove(&call, &staged.file);
        record(
            area.as_str(),
            json!({
                "upload": {"carrier": format!("{:?}", staged.carrier), "verified": format!("{:?}", staged.verified),
                           "size": staged.size, "path": staged.file.path.as_ref()},
                "same_digest": read,
                "removed": removed.map_or_else(|error| problem(&error), |()| json!(true)),
            }),
        );
    }
    Ok(())
}

/// Makes an encrypted UCS, gets it back and compares the digests.
fn ucs(name: &str) -> Result<(), Box<dyn Error>> {
    let resolver = |_: &SecretLookup| Ok(env::var("BIGIP_UCS_PASSPHRASE").ok().map(Into::into));
    let device = https::open(Some(Arc::new(resolver)))?.device("site")?;
    let artefact = Artefact::Ucs {
        name: FileName::new(name)?,
        passphrase: Some(SecretToken::new("ucs")?),
    };
    let call = Call::new();
    let made = match device.make_artefact(&call, &artefact, true) {
        Ok(made) => made,
        Err(error) => {
            record("ucs", error_json(&error));
            return Ok(());
        }
    };
    let fetched = device.fetch_artefact(&call, &made, 1 << 31);
    record(
        "ucs",
        json!({
            "path": made.file.path.as_ref(), "size": made.size, "sha256": made.digest.as_str(),
            "warnings": made.warnings,
            "same_digest": fetched.map_or_else(|error| error_json(&error), |file| json!(file.digest == made.digest)),
        }),
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.as_slice() {
        [command, names @ ..] if command == "save" => save(names),
        [command] if command == "files" => files(),
        [command, name] if command == "ucs" => ucs(name),
        _ => Err("use save PARTITION..., files or ucs NAME.ucs".into()),
    }
}
