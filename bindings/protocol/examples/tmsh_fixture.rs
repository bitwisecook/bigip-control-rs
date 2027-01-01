// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{io::Write as _, net::SocketAddr, sync::Arc, time::Duration};

use russh::{
    Channel, ChannelId, Error,
    server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session},
};
use tokio::net::TcpListener;

// The objects that the server gives come from a saved configuration.
const SNAPSHOT: &str = include_str!("../../../fixtures/archive-objects.scf");
const OBJECTS: [(&str, &str); 4] = [
    ("ltm virtual", "/Tenant/App/checkout"),
    ("ltm pool", "/Tenant/App/backend"),
    ("ltm rule", "/Tenant/App/policy"),
    ("ltm monitor tcp", "/Tenant/App/check"),
];
/// A load also looks for the fence of a transaction. This device has none.
const FENCE: &[u8] = b"tmsh -q -c 'cd / ; list ltm data-group internal /Tenant/bigip_fence";

struct Fixture;

// Takes the place of a device that has an SSH server. It knows only the commands below.
impl server::Server for Fixture {
    type Handler = Self;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self {
        Self
    }
}

impl server::Handler for Fixture {
    type Error = Error;

    // One user can log in with a password.
    fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> impl Future<Output = Result<Auth, Error>> + Send {
        std::future::ready(Ok(if (user, password) == ("reader", "fixture") {
            Auth::Accept
        } else {
            Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            }
        }))
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Error> {
        reply.accept().await;
        Ok(())
    }

    // Each command gives one object. The server also prints the command, so that a test can see
    // what the program sent.
    fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        let reply = OBJECTS.iter().find_map(|(kind, name)| {
            let header = format!("{kind} {name} {{");
            let logical = format!("tmsh list {kind} {name}");
            (command == logical.as_bytes()
                || command == format!("tmsh -q list {kind} {name}").as_bytes()
                || command
                    == format!("tmsh -q -c 'cd / ; list {kind} {name} all-properties'").as_bytes())
            .then(|| {
                // Take the text of the object from the saved configuration.
                let (_, tail) = SNAPSHOT.split_once(&header).expect("fixture object");
                let (body, _) = tail.split_once("\n}\n").expect("fixture end");
                (logical, format!("{header}{body}\n}}\n"))
            })
        });
        let result = (|| {
            session.channel_success(channel)?;
            if let Some((logical, output)) = reply {
                println!("{logical}");
                session.data(channel, output)?;
                session.exit_status_request(channel, 0)?;
            } else if command
                == b"tmsh -q modify ltm pool /Tenant/App/backend description maintained"
            {
                println!("tmsh modify ltm pool /Tenant/App/backend description maintained");
                session.data(channel, "done")?;
                session.exit_status_request(channel, 0)?;
            } else if command == b"true" || command.starts_with(FENCE) {
                session.exit_status_request(channel, 0)?;
            } else {
                // Each other command is an error.
                println!("unexpected SSH command");
                session.exit_status_request(channel, 1)?;
            }
            session.eof(channel)?;
            session.close(channel)
        })();
        std::future::ready(result)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Use the key that the test made, so that the client can know the server.
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected an SSH fixture host key")?;
    let key = russh::keys::load_secret_key(path, None)?;
    let config = Arc::new(server::Config {
        keys: vec![key],
        inactivity_timeout: Some(Duration::from_secs(10)),
        ..server::Config::default()
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        // Listen on this computer only, and print the port for the test.
        let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
        println!("{}", socket.local_addr()?.port());
        std::io::stdout().flush()?;
        Fixture.run_on_socket(config, &socket).await
    })?;
    Ok(())
}
