// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::error::Error;
use std::io::{self, Read, Write};

use tcl_bigip_rest::bindings::{MAX_REQUEST_BYTES, invoke_bytes};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg != "binding") || args.next().is_some() {
        return Err("usage: bigip-control-bridge [binding]".into());
    }

    let mut request = Vec::new();
    io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut request)?;
    writeln!(io::stdout().lock(), "{}", invoke_bytes(&request)?)?;
    Ok(())
}
