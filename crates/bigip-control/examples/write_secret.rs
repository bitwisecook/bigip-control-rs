// SPDX-License-Identifier: MIT

//! Writes a secret to one field of an object, and makes sure that the device
//! encrypted it.

use std::{env, error::Error, fs, io::ErrorKind, path::PathBuf, process::ExitCode};

use bigip_control::{
    Report,
    managed::RestConnection,
    secret::{
        ChainSecretResolver, EnvSecretResolver, ResolverError, SecretField, SecretLookup,
        SecretResolver, SecretState, SecretToken, SecretValue,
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
    let [component, object, name, secret] = arguments.as_slice() else {
        return Err("usage: write_secret COMPONENT OBJECT FIELD SECRET".into());
    };
    let host = env::var("BIGIP_HOST")?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    let connection = RestConnection {
        port,
        verify_tls,
        ..RestConnection::new(
            host,
            env::var("BIGIP_USERNAME")?,
            env::var("BIGIP_PASSWORD")?,
        )
    };
    // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with
    // that name.
    let secrets = ChainSecretResolver::new()
        .then(EnvSecretResolver::with_prefix("SHOP_"))
        .then(DirectorySecretResolver(
            env::var("SECRETS_DIRECTORY")?.into(),
        ));
    let device = connection.connect_for_writes()?.with_secrets(secrets);
    let field = SecretField::new(component.parse()?, object, name)?;
    match device.write_secret(&field, &SecretToken::new(secret)?) {
        Ok(SecretState::Encrypted) => println!("{field}: encrypted"),
        Ok(_) => println!("{field}: not shown"),
        Err(error) => {
            eprintln!("{}: {}", error.reason(), Report::new(&error));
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
