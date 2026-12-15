// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::c_char,
    panic::{AssertUnwindSafe, catch_unwind},
};

use tcl_bigip_rest::managed::{ObjectPath, ReadConnection, ReadSession};

use crate::{
    archive::{ArchiveRead, object_id, read_fields, string},
    boxed_reply,
};

#[repr(C)]
pub struct SshOptions {
    host: *const c_char,
    username: *const c_char,
    password: *const c_char,
    known_hosts: *const c_char,
    port: u16,
}

pub struct Session {
    pub(super) reader: ReadSession,
    pub(super) authority: String,
}

/// # Safety
/// Non-null options and its string fields are readable. The strings are
/// NUL-terminated. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_ssh(
    options: *const SshOptions,
    error: *mut *mut c_char,
) -> *mut Session {
    let result = catch_unwind(|| {
        let options = unsafe { options.as_ref() }.ok_or("missing SSH options")?;
        let host = unsafe { string(options.host) }?.to_owned();
        let authority = host.clone();
        let reader = ReadSession::open(ReadConnection::Ssh {
            host,
            username: unsafe { string(options.username) }?.into(),
            password: unsafe { string(options.password) }?.into(),
            known_hosts: unsafe { string(options.known_hosts) }?.into(),
            port: if options.port == 0 { 22 } else { options.port },
        })?;
        Ok(Session { reader, authority })
    });
    unsafe { boxed_reply(result, "SSH session failed", error) }
}

/// # Safety
/// A non-null session is an owned handle returned by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_free(session: *const Session) {
    if !session.is_null() {
        drop(unsafe { Box::from_raw(session.cast_mut()) });
    }
}

/// # Safety
/// Session is null or live. A non-null name is readable and NUL-terminated.
/// A nonempty fields array contains `field_count` readable C strings.
/// Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_read_object(
    session: *const Session,
    kind: u32,
    name: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    error: *mut *mut c_char,
) -> *mut ArchiveRead {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }.ok_or("missing managed session")?;
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        let id = object_id(&path, kind, &session.authority)?;
        let projection = unsafe { read_fields(fields, field_count) }?;
        session.reader.observe(None, &id, &projection)?.try_into()
    }));
    unsafe { boxed_reply(result, "managed observation failed", error) }
}
