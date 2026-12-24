// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shows what a Declarative Onboarding (DO) document changes on a device.

use bigip_control::baseline::onboarding::Effect;
use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, FieldState};
use serde_json::json;

/// Gives a value as text. A field without a value gives a dash.
fn text(state: Option<&FieldState>) -> String {
    let value = state.and_then(FieldState::value);
    value.map_or("-".into(), ToString::to_string)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // This device is a small test double, so the example needs no BIG-IP. It
    // has one VLAN with the default MTU.
    let fixture = bigip_transport_fixture::Device::with_pool("/Common/web", &[]);
    let vlan = json!({"tag": 10, "mtu": 1500});
    fixture.add_object("net/vlan", "/Common/internal", &vlan);

    // Connect to the device over REST. For a real BIG-IP, change only the
    // connection.
    let connection = Connection::fixture(fixture);
    let devices = [("east-a", RestDriver::new(connection))];
    let adaptor = Adaptor::open(devices, Providers::in_memory())?;
    let device = adaptor.device("east-a")?;

    // This is the DO document. It increases the MTU of the VLAN, and it adds a
    // self IP address and a user. The self IP address names its VLAN without
    // the folder, as DO permits.
    let document = json!({
        "class": "Device",
        "schemaVersion": "1.0.0",
        "Common": {
            "class": "Tenant",
            "internal": {
                "class": "VLAN",
                "tag": 10,
                "mtu": 9000,
                "interfaces": [{"name": "1.1", "tagged": false}],
            },
            "own": {
                "class": "SelfIp",
                "address": "192.0.2.5/24",
                "vlan": "internal",
            },
            "operator": {
                "class": "User",
                "userType": "regular",
                "password": "example-only",
            },
        },
    });

    // Read the objects that the document names, and compare each field. This
    // call only reads. It sends nothing to DO.
    let changes = device.onboarding_changes(&Call::new(), &document)?;

    for field in &changes.fields {
        // The key is the native object, such as `net vlan /Common/internal`.
        let key = field.key.as_ref().map_or("-".into(), ToString::to_string);
        // The effect says if the value changes. The two values of a secret are
        // always empty, so the password cannot get into a log.
        match field.effect {
            Effect::Same => println!("same    {key} {}", field.field),
            Effect::Change => println!(
                "change  {key} {}: {} becomes {}",
                field.field,
                text(field.now.as_ref()),
                text(field.after.as_ref()),
            ),
            Effect::Create => println!(
                "create  {key} {}: {}",
                field.field,
                text(field.after.as_ref()),
            ),
            Effect::Secret => println!("secret  {key} {}", field.field),
            // The library does not guess. Here it says why it cannot compare.
            other => println!("{other:?} {key} {}", field.field),
        }
    }

    // The typed objects of the document have links. Go from the self IP address
    // to its VLAN, with no search for a name.
    let view = &changes.document.view;
    let mut blocks = changes.document.objects_at("/Common/own");
    let own = blocks.next().ok_or("the document has no self IP")?;
    let vlan = view
        .get(own.key.as_ref().map_err(Clone::clone)?)
        .ok_or("the view has no self IP")?
        .link("vlan")?;
    println!("{} uses {vlan}", own.block);
    Ok(())
}
