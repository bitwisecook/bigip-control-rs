// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes a secret to one field of an object in a transaction. The device
//! gets the value; the preview, the journal and the output get only the token.
//!
//! ```text
//! cargo run -p bigip-control --example write_secret -- ltm/monitor/http /P/probe password checkout-probe
//! ```

#[path = "support/profile.rs"]
mod profile;

use std::{env, error::Error, fs, io::ErrorKind, path::PathBuf, process::ExitCode, sync::Arc};

use bigip_control::{
    Call, ObjectRef, Report,
    secret::{
        ChainSecretResolver, EnvSecretResolver, ResolverError, SecretLookup, SecretResolver,
        SecretToken, SecretValue,
    },
};

/// A resolver for secrets that another program, such as Vault Agent, writes to
/// files.
struct DirectorySecretResolver(PathBuf);

impl SecretResolver for DirectorySecretResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        let mut value = match fs::read(self.0.join(&lookup.location)) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if value.ends_with(b"\n") {
            value.pop();
        }
        Ok(Some(value.into()))
    }
}

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [kind, object, field, secret] = arguments.as_slice() else {
        return Err("usage: write_secret KIND OBJECT FIELD SECRET".into());
    };
    // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with
    // that name.
    let secrets = ChainSecretResolver::new()
        .then(EnvSecretResolver::with_prefix("SHOP_"))
        .then(DirectorySecretResolver(
            env::var("SECRETS_DIRECTORY")?.into(),
        ));
    let adaptor = profile::open(Some(Arc::new(secrets)))?;
    let call = Call::new();
    let key = ObjectRef::new(kind.as_str(), object);
    let mut tx = adaptor.device("site")?.transaction(None);
    tx.secret(&key, &[field], SecretToken::new(secret)?);
    // Without a record of the secret that it replaces, the write cannot be
    // undone. The preview says so; this program was asked for the write, so
    // it accepts it.
    tx.load(&call)?;
    for step in &tx.preview().irreversible {
        eprintln!("cannot be undone: {}", step.message);
    }
    tx.accept_irreversible();
    match tx.commit(&call) {
        Ok(outcome) if outcome.is_committed() => println!("{key} {field}: written"),
        Ok(_) => println!("{key} {field}: the journal records this token, so nothing was sent"),
        Err(error) => {
            eprintln!("{}: {}", error.problem().code, Report::new(&error));
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{}", Report::new(&*error));
        ExitCode::FAILURE
    })
}
