// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Sends saved requests through the protocol that the wrappers share.

use std::{env, error::Error, fs};

use bigip_control_protocol::invoke_bytes;

fn main() -> Result<(), Box<dyn Error>> {
    for path in env::args_os().skip(1) {
        println!("{}", invoke_bytes(&fs::read(path)?)?);
    }
    Ok(())
}
