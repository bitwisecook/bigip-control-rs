// SPDX-License-Identifier: MIT

//! The HTTPS connection of the examples, from the environment.

#![allow(dead_code, reason = "each example uses a part")]

use std::{env, error::Error, path::PathBuf, sync::Arc};

use bigip_control::{
    Call, Problem, Read, View,
    blocking::{Adaptor, Providers},
    credential::{CredentialProvider, Password},
    driver::rest::RestDriver,
    secret::SecretResolver,
    transport::{
        Connection,
        https::{CaCertificates, Options},
    },
};
use bigip_object::{ObjectRef, Presence};

/// The credentials provider of the examples: the password is in
/// `BIGIP_PASSWORD`, and the program reads it again at each login.
pub fn password() -> Arc<dyn CredentialProvider> {
    Arc::new(|_: &Call, _: &str, _: &str| {
        env::var("BIGIP_PASSWORD").map(Password::from).map_err(|_| {
            Problem::new(
                bigip_control::Class::MissingInput,
                "example.password",
                "BIGIP_PASSWORD is not set",
            )
        })
    })
}

/// The HTTPS connection to `BIGIP_HOST` and `BIGIP_REST_PORT`, for
/// `BIGIP_USERNAME`.
pub fn connection() -> Result<Connection, Box<dyn Error>> {
    let host = env::var("BIGIP_HOST")?;
    let port: u16 = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    // The certificate authority of your company or lab, if it is not a public one.
    let ca_file = env::var_os("BIGIP_CA_FILE").map(PathBuf::from);
    let options = Options {
        verify_tls: host != "127.0.0.1"
            || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
        ca: CaCertificates::from_options(ca_file.as_deref(), None)?,
        ..Options::default()
    };
    Ok(Connection::https(
        &format!("{host}:{port}"),
        &env::var("BIGIP_USERNAME")?,
        &options,
    )?)
}

/// An adaptor with one device, `site`, over HTTPS, as [`connection`]. The
/// journal is in `BIGIP_JOURNAL`, or `./journal`. A resolver gives the
/// drivers the values of secret tokens.
pub fn open(secrets: Option<Arc<dyn SecretResolver>>) -> Result<Adaptor, Box<dyn Error>> {
    let journal = env::var("BIGIP_JOURNAL").unwrap_or_else(|_| "journal".into());
    let providers = Providers::journal(journal)?.credentials(password());
    Ok(Adaptor::open(
        [("site", RestDriver::new(connection()?))],
        match secrets {
            Some(resolver) => providers.secrets(resolver),
            None => providers,
        },
    )?)
}

/// One read of the object with this key from the device of [`connection`].
pub fn load(key: &ObjectRef) -> Result<View, Box<dyn Error>> {
    let providers = Providers::in_memory().credentials(password());
    let adaptor = Adaptor::open([("site", RestDriver::new(connection()?))], providers)?;
    let view = adaptor
        .device("site")?
        .load(&Call::new(), Read::key(key.clone()))?;
    let observed = view.observation(key);
    if observed.is_none_or(|observed| observed.presence != Presence::Present) {
        return Err(format!("{key} is not present").into());
    }
    Ok(view)
}
