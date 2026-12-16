// SPDX-License-Identifier: MIT

//! Checks that an agent can supply the secrets of a plan.

use std::{env, error::Error, fs, io::ErrorKind, path::Path};

use bigip_control::{
    estate::{Manifest, Plan},
    secret::{ResolverError, SecretAgent, SecretLookup, SecretValue},
};

/// Reads a secret that another program, such as Vault Agent, writes to a file.
fn mounted_file(lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
    let directory = lookup.settings.get("directory").ok_or("no directory")?;
    let mut value = match fs::read(Path::new(directory).join(&lookup.location)) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if value.ends_with(b"\n") {
        value.pop();
    }
    Ok(Some(value.into()))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let (Some(map), Some(manifest)) = (arguments.next(), arguments.next()) else {
        return Err("usage: secrets agent.toml manifest.json".into());
    };
    let agent =
        SecretAgent::new(fs::read_to_string(map)?.parse()?).with_resolver("file", mounted_file);
    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest)?)?;
    let plan = Plan::build(manifest)?;
    for (authority, tokens) in plan.secrets() {
        for token in tokens {
            match agent.get(plan.application(), &token) {
                Ok(value) => println!("{authority} {token} {} bytes", value.reveal().len()),
                Err(error) => println!("{authority} {token} {}", error.reason()),
            }
        }
    }
    Ok(())
}
