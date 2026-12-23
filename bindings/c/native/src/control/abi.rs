// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The version of the C ABI, which a caller compares with the version of its
//! headers.

use bigip_control::{Class, Problem};

use super::error::{ErrorOut, done};

/// `BIGIP_ABI_VERSION` in `bigip/call.h`.
const VERSION: u32 = 1;

/// The version of the ABI of this library.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_abi_version() -> u32 {
    VERSION
}

/// Refuses a caller that was compiled for another version.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_abi_check(version: u32, error: ErrorOut<'_>) -> u32 {
    done(error, || {
        if version == VERSION {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.abi.version",
            format!(
                "the native library has version {VERSION} of the ABI, and the binding needs \
                 version {version}: install both from the same release"
            ),
        )
        .into())
    })
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::VERSION;

    /// Each place that names the version, with the text before the number.
    const PLACES: [(&str, &str); 7] = [
        ("c/bigip/call.h", "#define BIGIP_ABI_VERSION "),
        (
            "java/src/io/github/bitwisecook/bigip/NativeLibrary.java",
            "int ABI_VERSION = ",
        ),
        ("js/adaptor/native.mjs", "const ABI_VERSION = "),
        ("python/python/bigip_control/_abi.py", "_ABI_VERSION = "),
        ("python/src/lib.rs", "const ABI_VERSION: u32 = "),
        ("ruby/lib/bigip/adaptor/native.rb", "ABI_VERSION = "),
        ("tcl/pkgIndex.tcl", "set bigip_abi_version "),
    ];

    #[test]
    fn each_binding_names_the_version_of_the_library() {
        let bindings = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (file, before) in PLACES {
            let text = fs::read_to_string(bindings.join(file)).unwrap();
            let (_, after) = text
                .split_once(before)
                .unwrap_or_else(|| panic!("{file}: no version"));
            let number: String = after.chars().take_while(char::is_ascii_digit).collect();
            assert_eq!(number, VERSION.to_string(), "{file}");
        }
    }
}
