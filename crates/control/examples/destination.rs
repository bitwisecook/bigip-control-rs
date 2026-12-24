// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_conf_tree::value::{Address, Destination};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/Common/apps/[2001:db8::1%0]:any".to_owned());
    let endpoint = Destination::parse(&source)?;
    match endpoint.address {
        Address::Ip(value) => println!("IP address {}", value.addr),
        Address::Fqdn(value) => println!("FQDN {value}"),
        Address::Wildcard(value) => println!("wildcard {value}"),
        Address::Named(value) => println!("virtual address {value}"),
    }
    if let Some(domain) = endpoint.route_domain {
        println!("Route domain {}", domain.id);
    }
    if !endpoint.port.spelling.is_empty() {
        println!("Port {} ({})", endpoint.port.port, endpoint.port.spelling);
    }
    if let Some(folder) = endpoint.folder {
        println!("Folder {folder}");
    }
    Ok(())
}
