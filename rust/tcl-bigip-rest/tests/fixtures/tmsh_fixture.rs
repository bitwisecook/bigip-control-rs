// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{io::Write as _, net::SocketAddr, sync::Arc, time::Duration};

use russh::{
    Channel, ChannelId, Error,
    server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session},
};
use tokio::net::TcpListener;

const SNAPSHOT: &str = include_str!("../../../../wrapper/examples/archive-objects.scf");
const OBJECTS: [(&str, &str); 4] = [
    ("ltm virtual", "/Tenant/App/checkout"),
    ("ltm pool", "/Tenant/App/backend"),
    ("ltm rule", "/Tenant/App/policy"),
    ("ltm monitor tcp", "/Tenant/App/check"),
];

struct Fixture;

impl server::Server for Fixture {
    type Handler = Self;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self {
        Self
    }
}

impl server::Handler for Fixture {
    type Error = Error;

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

    fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        let reply = OBJECTS.iter().find_map(|(kind, name)| {
            let header = format!("{kind} {name} {{");
            (command == format!("tmsh list {kind} {name}").as_bytes()).then(|| {
                let (_, tail) = SNAPSHOT.split_once(&header).expect("fixture object");
                let (body, _) = tail.split_once("\n}\n").expect("fixture end");
                format!("{header}{body}\n}}\n")
            })
        });
        let result = (|| {
            session.channel_success(channel)?;
            if let Some(output) = reply {
                println!("{}", String::from_utf8_lossy(command));
                session.data(channel, output)?;
                session.exit_status_request(channel, 0)?;
            } else {
                session.exit_status_request(channel, 1)?;
            }
            session.eof(channel)?;
            session.close(channel)
        })();
        std::future::ready(result)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
        let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
        println!("{}", socket.local_addr()?.port());
        std::io::stdout().flush()?;
        Fixture.run_on_socket(config, &socket).await
    })?;
    Ok(())
}
