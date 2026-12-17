// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use bigip_control::{
    Report,
    declared::{ApplicationPath, Declaration, Plan, Resource},
    managed::{ReadSession, RestConnection},
};
use serde_json::json;

fn shop(application: &ApplicationPath, description: &str) -> Result<Declaration, Box<dyn Error>> {
    let pool = json!({
        "name": "web",
        "description": description,
        "members": [{"name": "192.0.2.10:80"}],
    });
    let resources = vec![Resource::new("tm:ltm:pool", pool)?];
    Ok(Declaration::new(application.clone(), resources)?)
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let application: ApplicationPath = arguments
        .next()
        .ok_or("supply the path of the application")?
        .parse()?;
    let host = env::var("BIGIP_HOST")?;
    let connection = RestConnection {
        port: env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?,
        verify_tls: host != "127.0.0.1"
            || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
        ..RestConnection::new(
            host,
            env::var("BIGIP_USERNAME")?,
            env::var("BIGIP_PASSWORD")?,
        )
    };
    let previous = shop(&application, "before")?;
    let plan = Plan::new(Some(previous), Some(shop(&application, "after")?))?;
    if arguments.next().as_deref() == Some("--apply") {
        // Nothing else can change the application at the same time.
        let applied = connection
            .connect_for_writes()?
            .apply_declared(&plan, true)?;
        println!("{} {}", applied.application, json!(applied.action));
        return Ok(());
    }

    let session = ReadSession::open(connection)?;
    let list = session.declared_applications()?;
    println!(
        "{} {} {}",
        list.device.member, list.device.version, list.device.build
    );
    for path in list.applications {
        println!("{path}");
    }
    if let Some(observed) = session.declared_application(&application)?.application {
        for resource in observed.resources {
            println!("{} {}", resource.kind, resource.path);
        }
    }
    for change in plan.changes() {
        println!("{} {}", change.resource, change.properties.join(" "));
    }
    let check = session.check_declared(&plan)?;
    println!("ready {}", check.is_ready());
    for blocker in &check.blockers {
        println!("{blocker}");
    }
    for doubt in check.comparison.iter().flat_map(|found| &found.unconfirmed) {
        println!("{} {}", doubt.resource, doubt.property);
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{}", Report::new(&*error));
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
