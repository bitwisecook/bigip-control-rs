// SPDX-License-Identifier: MIT

//! The REST profile of the examples, from the environment.

use std::{env, error::Error, sync::Arc};

use bigip_control::{
    Credentials,
    blocking::{Adaptor, Profile, Providers},
    secret::SecretResolver,
    transport::https::Options,
};

/// An adaptor with one device, `site`, over HTTPS: `BIGIP_HOST`,
/// `BIGIP_REST_PORT`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. The journal is
/// in `BIGIP_JOURNAL`, or `./journal`. A resolver gives the drivers the
/// values of secret tokens.
pub fn open(secrets: Option<Arc<dyn SecretResolver>>) -> Result<Adaptor, Box<dyn Error>> {
    let host = env::var("BIGIP_HOST")?;
    let port: u16 = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    let options = Options {
        verify_tls: host != "127.0.0.1"
            || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
        ..Options::default()
    };
    let credentials = Credentials::Login {
        user: env::var("BIGIP_USERNAME")?,
        password: env::var("BIGIP_PASSWORD")?,
        provider: "tmos".into(),
    };
    let profile = Profile::https(&format!("{host}:{port}"), credentials, &options)?;
    let journal = env::var("BIGIP_JOURNAL").unwrap_or_else(|_| "journal".into());
    Ok(Adaptor::open(
        [("site", profile)],
        match secrets {
            Some(resolver) => Providers::journal(journal)?.secrets(resolver),
            None => Providers::journal(journal)?,
        },
    )?)
}
