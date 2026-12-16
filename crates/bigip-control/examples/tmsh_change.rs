// SPDX-License-Identifier: MIT

//! Reads the description of a pool through tmsh, and changes it.

use std::{env, error::Error, process::ExitCode};

use bigip_control::{
    Report,
    managed::{
        RestConnection, TmshTransport,
        tmsh::{ChangeError, ChangeTransport, Command, Mode, Query, Verb, Writer},
    },
};

fn show<T: ChangeTransport + TmshTransport>(
    device: &Writer<T>,
    pool: &str,
) -> Result<(), Box<dyn Error>> {
    let output = device.read(&Query::list("ltm pool".parse()?).named(pool))?;
    for entry in output.entries.unwrap_or_default() {
        for (name, value) in entry.settings() {
            if name == "description" {
                println!("{pool} has description {value}");
            }
        }
    }
    Ok(())
}

fn change<T: ChangeTransport + TmshTransport>(
    device: &Writer<T>,
    pool: &str,
    description: &str,
) -> Result<(), Box<dyn Error>> {
    show(device, pool)?;
    let command = Command::new(Verb::Modify, "ltm pool".parse()?)
        .named(pool)
        .argument("description")
        .argument(description);
    // The device finds the errors, and changes nothing.
    device.transaction(std::slice::from_ref(&command), Mode::Validate)?;
    device.run(&command)?;
    show(device, pool)
}

fn run() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [pool, description] = arguments.as_slice() else {
        return Err("usage: tmsh_change POOL DESCRIPTION".into());
    };
    let host = env::var("BIGIP_HOST")?;
    let username = env::var("BIGIP_USERNAME")?;
    let password = env::var("BIGIP_PASSWORD")?;
    match env::var("BIGIP_TMSH_TRANSPORT").as_deref().unwrap_or("ssh") {
        #[cfg(feature = "ssh")]
        "ssh" => {
            let connection = bigip_control::managed::SshConnection {
                host,
                username,
                password,
                known_hosts: env::var_os("BIGIP_KNOWN_HOSTS")
                    .ok_or("set BIGIP_KNOWN_HOSTS")?
                    .into(),
                port: env::var("BIGIP_SSH_PORT").map_or(Ok(22), |value| value.parse())?,
            };
            change(&Writer::new(connection), pool, description)
        }
        #[cfg(not(feature = "ssh"))]
        "ssh" => Err("enable the ssh feature or set BIGIP_TMSH_TRANSPORT=rest".into()),
        "rest" => {
            let connection = RestConnection {
                port: env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?,
                verify_tls: host != "127.0.0.1"
                    || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
                ..RestConnection::new(host, username, password)
            };
            change(
                &Writer::new(connection.connect_for_writes()?),
                pool,
                description,
            )
        }
        _ => Err("BIGIP_TMSH_TRANSPORT must be ssh or rest".into()),
    }
}

fn main() -> ExitCode {
    let Err(error) = run() else {
        return ExitCode::SUCCESS;
    };
    match error.downcast_ref::<ChangeError>() {
        Some(change) => eprintln!("{:?}: {}", change.delivery(), Report::new(change)),
        None => eprintln!("{}", Report::new(&*error)),
    }
    ExitCode::FAILURE
}
