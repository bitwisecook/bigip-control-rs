// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads an AS3 declaration, follows its links, and adds a pool to it.
//!
//! usage: `as3_declaration FILE`

use std::error::Error;

use bigip_application::as3::{
    Certificate, Declaration, Place, Pool, PoolMember, PoolMonitor, TlsServer,
};
use bigip_application::document::Target;

fn main() -> Result<(), Box<dyn Error>> {
    let file = std::env::args()
        .nth(1)
        .ok_or("usage: as3_declaration FILE")?;

    // A known property with a wrong type stops here. The error has the path of
    // the property, and never its value.
    let text = std::fs::read_to_string(file)?;
    let mut declaration = Declaration::from_json(serde_json::from_str(&text)?)?;

    // A name that the types do not know is a warning. The version of AS3 on the
    // device can have it.
    for warning in declaration.warnings() {
        println!("warning: {warning}");
    }

    // Each object has a place: its tenant, its application and its name.
    for (place, class) in declaration.objects() {
        println!("{place}: {class}");
    }

    // Read each pool as a typed object. A property that the declaration leaves
    // out is `None`.
    for (place, pool) in declaration.of::<Pool>()? {
        for member in pool.members.unwrap_or_default() {
            let addresses = member.server_addresses.unwrap_or_default();
            println!(
                "{place}: {} addresses, port {}",
                addresses.len(),
                member.service_port
            );
        }
    }

    // Follow each link. A link can go to an object of the declaration, to an
    // object that the device already has, or to nothing.
    for link in declaration.links() {
        if let Some((place, tls)) = declaration.follow::<TlsServer>(&link)? {
            println!("{} uses the TLS server {place}", link.path);
            // From the TLS server, follow the links to its certificates.
            for number in 0..tls.certificates.len() {
                let property = format!("certificates/{number}/certificate");
                let Some(link) = declaration.link(&place, &property) else {
                    continue;
                };
                if let Some((place, certificate)) = declaration.follow::<Certificate>(&link)? {
                    // The debug text of a certificate does not show its key.
                    println!("the certificate is {place}: {certificate:?}");
                }
            }
        } else if let Target::Device { path, kinds } = &link.target {
            println!("{} names {path} on the device, {kinds:?}", link.path);
        } else if link.target == Target::Missing {
            println!("{} names nothing", link.path);
        }
    }

    // Make a new pool. `new` takes the properties that AS3 always needs, and
    // each other property is a field.
    let mut member = PoolMember::new(8080);
    member.server_addresses = Some(vec!["192.0.2.10".parse()?, "192.0.2.11".parse()?]);
    let mut pool = Pool::default();
    pool.members = Some(vec![member]);
    pool.monitors = Some(vec![PoolMonitor::Http]);

    // The tenant and the application appear if the declaration does not have
    // them.
    let place = Place::new("example", "web", "web-pool");
    declaration.insert(&place, pool);

    // This is the JSON that AS3 takes. It can have secrets, so show one object.
    let found = declaration.as_json().pointer("/example/web/web-pool");
    println!("{:#}", found.unwrap_or(&serde_json::Value::Null));
    Ok(())
}
