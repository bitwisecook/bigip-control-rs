// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};

use tcl_bigip_rest::managed::{ObjectPath, ReadConnection, ReadSession, ltm::LtmRead};

use crate::{
    Endpoint,
    archive::{ArchiveRead, ReadState, object_id, read_fields, string},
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

pub struct PoolMembers {
    state: ReadState,
    revision: Option<CString>,
    entries: Vec<(CString, Option<Endpoint>)>,
}

#[repr(C)]
pub struct PoolMember {
    name: *const c_char,
    endpoint: *const Endpoint,
}

/// # Safety
/// Session is null or live. A non-null name is readable and NUL-terminated.
/// Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_pool_members(
    session: *const Session,
    name: *const c_char,
    error: *mut *mut c_char,
) -> *mut PoolMembers {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }.ok_or("missing managed session")?;
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        let resolved = session.reader.ltm(&session.authority).pool_members(&path)?;
        let (state, revision, entries) = match resolved {
            LtmRead::Present { revision, value } => (ReadState::Present, Some(revision), value),
            LtmRead::Absent { revision } => {
                let state = if revision.is_some() {
                    ReadState::VersionedAbsent
                } else {
                    ReadState::Absent
                };
                (state, revision, Vec::new())
            }
            LtmRead::Unknown => (ReadState::Unknown, None, Vec::new()),
        };
        let entries = entries
            .into_iter()
            .map(|member| {
                Ok((
                    CString::new(member.name)?,
                    member
                        .endpoint
                        .map(Endpoint::from_destination)
                        .transpose()?,
                ))
            })
            .collect::<Result<_, Box<dyn std::error::Error>>>()?;
        Ok(PoolMembers {
            state,
            revision: revision.map(CString::new).transpose()?,
            entries,
        })
    }));
    unsafe { boxed_reply(result, "managed pool member read failed", error) }
}

/// # Safety
/// Read is null or an owned pool member result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_members_free(read: *const PoolMembers) {
    if !read.is_null() {
        drop(unsafe { Box::from_raw(read.cast_mut()) });
    }
}

/// # Safety
/// Read is null or a live pool member result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_members_state(read: *const PoolMembers) -> ReadState {
    unsafe { read.as_ref() }.map_or(ReadState::Invalid, |read| read.state)
}

/// # Safety
/// Read is null or a live pool member result. The revision is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_members_revision(read: *const PoolMembers) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.revision.as_ref())
        .map_or(ptr::null(), |revision| revision.as_ptr())
}

/// # Safety
/// Read is null or a live pool member result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_members_count(read: *const PoolMembers) -> usize {
    unsafe { read.as_ref() }.map_or(0, |read| read.entries.len())
}

/// # Safety
/// Read is null or a live pool member result. Non-null member is writable.
/// The output fields are borrowed from the result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_members_at(
    read: *const PoolMembers,
    index: usize,
    member: *mut PoolMember,
) -> bool {
    let Some((name, endpoint)) = unsafe { read.as_ref() }.and_then(|read| read.entries.get(index))
    else {
        return false;
    };
    if member.is_null() {
        return false;
    }
    unsafe {
        member.write(PoolMember {
            name: name.as_ptr(),
            endpoint: endpoint.as_ref().map_or(ptr::null(), ptr::from_ref),
        });
    }
    true
}
