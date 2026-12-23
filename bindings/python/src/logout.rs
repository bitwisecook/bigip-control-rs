// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The logouts of iControl REST. Python can drop each object with the GIL held,
//! so no drop waits for a device. The exit of the process waits instead, and
//! closes each session that is still open.

use bigip_control::logout;

extern "C" fn exit() {
    logout::exit();
}

pub(crate) fn in_background() {
    logout::in_background();
    // SAFETY: the function uses no Python API. A full table is no error: then
    // only the exit can leave a token.
    unsafe {
        pyo3::ffi::Py_AtExit(Some(exit));
    }
}
