// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shows the certificate and the key of each client SSL profile of a virtual
//! server.
//!
//! The program reads a UCS archive. It does not connect to a device, and it
//! changes nothing.
//!
//! ```text
//! cargo run --features model-ltm,model-sys --example certificate_path -- backup.ucs /Shop/checkout
//! ```

use std::error::Error;

use bigip_control::{
    Call, Read,
    blocking::{Adaptor, Driver, Providers},
    driver::archive::{ArchiveDriver, Format},
    model::{self, ltm},
    transport::Connection,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: certificate_path ARCHIVE VIRTUAL_SERVER";
    let (archive, name) = (args.next().ok_or(usage)?, args.next().ok_or(usage)?);

    // Open the archive as a device. A live device uses the same steps after this one.
    let driver = ArchiveDriver::new(Connection::file(archive));
    let driver = Driver::archive(&driver, Some(Format::Ucs), None);
    let adaptor = Adaptor::open([("backup", driver)], Providers::in_memory())?;
    let device = adaptor.device("backup")?;

    // Load the virtual servers and all the objects on the two paths.
    // This is the only step that reads. The steps after it use the view.
    let read = Read::kind(ltm::Virtual::KIND)
        .follow("profiles.cert-key-chain.cert")
        .follow("profiles.cert-key-chain.key");
    let view = device.load(&Call::new(), read)?;
    let servers = model::all::<ltm::Virtual>(&view)?;
    let server = servers.get(&*name).ok_or("no such virtual server")?;

    // A virtual server can have many profiles, for example TCP and HTTP.
    // Use only the client SSL profiles, because they hold the certificates for clients.
    for profile in server.profiles().of::<ltm::ProfileClientSsl>() {
        let profile = profile?;

        // A profile can have more than one pair, for example one for RSA and one for ECDSA.
        for entry in profile.cert_key_chain()?.values() {
            // Follow the links to the certificate and to the key.
            let (Some(certificate), Some(key)) = (entry.cert()?, entry.key()?) else {
                continue;
            };

            // Show the serial number. The library reads it from the certificate file.
            let serial = certificate.serial_number()?.unwrap_or_default();
            println!(
                "certificate {} {serial}",
                certificate.name().unwrap_or_default()
            );

            // Compare the public key of the certificate with the public key of the key.
            // A key with a passphrase gives an error, because the archive does not show its public key.
            match certificate.matches(&key) {
                Ok(true) => println!("the pair matches"),
                Ok(false) => println!("the pair does not match"),
                Err(error) => println!("no answer: {}", error.problem().code),
            }
        }
    }
    Ok(())
}
