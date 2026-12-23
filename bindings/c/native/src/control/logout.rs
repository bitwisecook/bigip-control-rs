// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The logouts of iControl REST. A garbage collector can free each handle, so
//! no free waits for a device. The exit of the process waits instead, and
//! closes each session that is still open.

use bigip_control::logout;

/// Waits for the logouts that frees started, for about 2 seconds at most.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_logout_wait() {
    logout::wait();
}

/// Gives back the token of each login that is left, and waits as
/// `bigip_logout_wait`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_logout_all() {
    logout::exit();
}

pub(super) fn in_background() {
    logout::in_background();
    #[cfg(unix)]
    {
        use std::ffi::c_int;
        use std::sync::Once;

        unsafe extern "C" {
            fn atexit(function: extern "C" fn()) -> c_int;
        }
        static AT_EXIT: Once = Once::new();
        // SAFETY: the function takes no argument, and the process keeps it.
        AT_EXIT.call_once(|| unsafe {
            atexit(bigip_logout_all);
        });
    }
}
