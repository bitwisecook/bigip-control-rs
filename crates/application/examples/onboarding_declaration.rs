// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads a declaration of Declarative Onboarding, and adds a self IP to it.
//!
//! usage: `onboarding_declaration FILE`

use std::error::Error;

use bigip_application::document::Target;
use bigip_application::onboarding::{Declaration, SelfIp, SelfIpAllowService, Vlan};

fn main() -> Result<(), Box<dyn Error>> {
    let file = std::env::args()
        .nth(1)
        .ok_or("usage: onboarding_declaration FILE")?;

    // A known property with a wrong type stops here. The error has the path of
    // the property, and never its value.
    let text = std::fs::read_to_string(file)?;
    let mut declaration = Declaration::from_json(serde_json::from_str(&text)?)?;

    // A name that the types do not know is a warning. The version of DO on the
    // device can have it.
    for warning in declaration.warnings() {
        println!("warning: {warning}");
    }

    // Read each object as the type of its class. The name of an SNMP community
    // is a secret, so show only the class.
    for (name, class) in declaration.names() {
        match declaration.object(name) {
            Ok(_) => println!("{class}"),
            Err(problem) => println!("{class}: not read: {problem}"),
        }
    }

    // Follow each link from one object to another. Use the typed properties of
    // the object at the end of the link.
    for link in declaration.links() {
        if let Some((name, vlan)) = declaration.follow::<Vlan>(&link)? {
            println!("{} names the VLAN {name}, tag {:?}", link.path, vlan.tag);
        } else if let Target::Device { path, kinds } = &link.target {
            println!("{} names {path} on the device, {kinds:?}", link.path);
        } else if link.target == Target::Missing {
            println!("{} names nothing", link.path);
        }
    }

    // Make a new object. `new` takes the properties that DO always needs, and
    // each other property is a field.
    let mut address = SelfIp::new("192.0.2.5/24".parse()?, "internal");
    address.allow_service = Some(SelfIpAllowService::None);
    declaration.insert("example-self", address);

    // This is the JSON that DO takes. It can have secrets, so show one object.
    let common = &declaration.as_json()["Common"];
    println!("{:#}", common["example-self"]);
    Ok(())
}
