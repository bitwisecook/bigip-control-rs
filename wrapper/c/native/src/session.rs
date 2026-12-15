// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};

use tcl_bigip_rest::managed::{
    MonitorPolicy, ObjectPath, ReadConnection, ReadSession,
    ltm::{LtmRead, MonitorTiming, PoolConfiguration, PoolMember as LtmPoolMember},
};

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
    policy: Option<PoolPolicy>,
}

struct PoolPolicy {
    mode: MonitorMode,
    minimum: usize,
    monitors: Vec<CString>,
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum MonitorMode {
    Inherit = 1,
    Disabled,
    AllOf,
    AtLeast,
}

#[repr(C)]
pub struct PoolMonitorPolicy {
    mode: MonitorMode,
    minimum: usize,
    monitor_count: usize,
}

type PoolResult = Result<PoolMembers, Box<dyn std::error::Error>>;

impl PoolMembers {
    fn from_read<T>(
        result: LtmRead<T>,
        parts: impl FnOnce(T) -> (Vec<LtmPoolMember>, Option<MonitorPolicy>),
    ) -> PoolResult {
        let (state, revision, value) = read_parts(result);
        let (members, policy) = value.map_or_else(|| (Vec::new(), None), parts);
        let entries = members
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
        Ok(Self {
            state,
            revision: revision.map(CString::new).transpose()?,
            entries,
            policy: policy.map(PoolPolicy::try_from).transpose()?,
        })
    }
}

impl TryFrom<MonitorPolicy> for PoolPolicy {
    type Error = std::ffi::NulError;

    fn try_from(value: MonitorPolicy) -> Result<Self, Self::Error> {
        let (mode, minimum, monitors) = match value {
            MonitorPolicy::Inherit => (MonitorMode::Inherit, 0, Vec::new()),
            MonitorPolicy::Disabled => (MonitorMode::Disabled, 0, Vec::new()),
            MonitorPolicy::AllOf(monitors) => (MonitorMode::AllOf, 0, monitors),
            MonitorPolicy::AtLeast { minimum, monitors } => {
                (MonitorMode::AtLeast, minimum, monitors)
            }
        };
        let monitors = monitors
            .into_iter()
            .map(|path| CString::new(path.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            mode,
            minimum,
            monitors,
        })
    }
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
    unsafe {
        read_ltm(session, name, error, |session, path| {
            let result = session.reader.ltm(&session.authority).pool_members(path)?;
            PoolMembers::from_read(result, |members| (members, None))
        })
    }
}

/// # Safety
/// Session is null or live. A non-null name is readable and NUL-terminated.
/// Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_pool_configuration(
    session: *const Session,
    name: *const c_char,
    error: *mut *mut c_char,
) -> *mut PoolMembers {
    unsafe {
        read_ltm(session, name, error, |session, path| {
            let result = session
                .reader
                .ltm(&session.authority)
                .pool_configuration(path)?;
            PoolMembers::from_read(
                result,
                |PoolConfiguration {
                     members,
                     monitor_policy,
                 }| { (members, Some(monitor_policy)) },
            )
        })
    }
}

fn read_parts<T>(result: LtmRead<T>) -> (ReadState, Option<String>, Option<T>) {
    match result {
        LtmRead::Present { revision, value } => (ReadState::Present, Some(revision), Some(value)),
        LtmRead::Absent { revision } => {
            let state = if revision.is_some() {
                ReadState::VersionedAbsent
            } else {
                ReadState::Absent
            };
            (state, revision, None)
        }
        LtmRead::Unknown => (ReadState::Unknown, None, None),
    }
}

unsafe fn read_ltm<T>(
    session: *const Session,
    name: *const c_char,
    error: *mut *mut c_char,
    read: impl FnOnce(&Session, &ObjectPath) -> Result<T, Box<dyn std::error::Error>>,
) -> *mut T {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }.ok_or("missing managed session")?;
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        read(session, &path)
    }));
    unsafe { boxed_reply(result, "managed LTM read failed", error) }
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

/// # Safety
/// Read is null or a live pool member result. A non-null output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_monitor_policy(
    read: *const PoolMembers,
    output: *mut PoolMonitorPolicy,
) -> bool {
    let Some(policy) = unsafe { read.as_ref() }.and_then(|read| read.policy.as_ref()) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe {
        output.write(PoolMonitorPolicy {
            mode: policy.mode,
            minimum: policy.minimum,
            monitor_count: policy.monitors.len(),
        });
    }
    true
}

/// # Safety
/// Read is null or a live pool member result. The monitor path is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_monitor_at(
    read: *const PoolMembers,
    index: usize,
) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.policy.as_ref())
        .and_then(|policy| policy.monitors.get(index))
        .map_or(ptr::null(), |name| name.as_ptr())
}

pub struct VirtualRead {
    state: ReadState,
    revision: Option<CString>,
    configuration: Option<VirtualConfiguration>,
}

struct VirtualConfiguration {
    destination: Endpoint,
    pool: Option<CString>,
    rules: Vec<CString>,
}

#[repr(C)]
pub struct VirtualConfigurationView {
    destination: *const Endpoint,
    pool: *const c_char,
    rule_count: usize,
}

/// # Safety
/// Session is null or live. A non-null name is readable and NUL-terminated.
/// Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_virtual_configuration(
    session: *const Session,
    name: *const c_char,
    error: *mut *mut c_char,
) -> *mut VirtualRead {
    unsafe {
        read_ltm(session, name, error, |session, path| {
            let result = session
                .reader
                .ltm(&session.authority)
                .virtual_configuration(path)?;
            let (state, revision, value) = read_parts(result);
            let configuration = value
                .map(|value| -> Result<_, Box<dyn std::error::Error>> {
                    Ok(VirtualConfiguration {
                        destination: Endpoint::from_destination(value.destination)?,
                        pool: value
                            .pool
                            .map(|pool| CString::new(pool.to_string()))
                            .transpose()?,
                        rules: value
                            .rules
                            .into_iter()
                            .map(|rule| CString::new(rule.to_string()))
                            .collect::<Result<_, _>>()?,
                    })
                })
                .transpose()?;
            Ok(VirtualRead {
                state,
                revision: revision.map(CString::new).transpose()?,
                configuration,
            })
        })
    }
}

/// # Safety
/// Read is null or an owned virtual configuration observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_virtual_read_free(read: *const VirtualRead) {
    if !read.is_null() {
        drop(unsafe { Box::from_raw(read.cast_mut()) });
    }
}

/// # Safety
/// Read is null or a live virtual configuration observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_virtual_read_state(read: *const VirtualRead) -> ReadState {
    unsafe { read.as_ref() }.map_or(ReadState::Invalid, |read| read.state)
}

/// # Safety
/// Read is null or a live virtual configuration observation. The revision is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_virtual_read_revision(read: *const VirtualRead) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.revision.as_ref())
        .map_or(ptr::null(), |revision| revision.as_ptr())
}

/// # Safety
/// Read is null or a live observation. Non-null output is writable.
/// The output fields are borrowed from the observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_virtual_read_configuration(
    read: *const VirtualRead,
    output: *mut VirtualConfigurationView,
) -> bool {
    let Some(value) = unsafe { read.as_ref() }.and_then(|read| read.configuration.as_ref()) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe {
        output.write(VirtualConfigurationView {
            destination: &raw const value.destination,
            pool: value
                .pool
                .as_ref()
                .map_or(ptr::null(), |pool| pool.as_ptr()),
            rule_count: value.rules.len(),
        });
    }
    true
}

/// # Safety
/// Read is null or a live observation. The rule path is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_virtual_read_rule_at(
    read: *const VirtualRead,
    index: usize,
) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.configuration.as_ref())
        .and_then(|value| value.rules.get(index))
        .map_or(ptr::null(), |rule| rule.as_ptr())
}

pub struct MonitorRead {
    state: ReadState,
    revision: Option<CString>,
    timing: Option<MonitorTiming>,
}

#[repr(C)]
pub struct MonitorTimingValues {
    interval: u64,
    timeout: u64,
}

/// # Safety
/// Session is null or live. A non-null name is readable and NUL-terminated.
/// Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_monitor_timing(
    session: *const Session,
    name: *const c_char,
    error: *mut *mut c_char,
) -> *mut MonitorRead {
    unsafe {
        read_ltm(session, name, error, |session, path| {
            let result = session
                .reader
                .ltm(&session.authority)
                .monitor_timing(path)?;
            let (state, revision, timing) = read_parts(result);
            Ok(MonitorRead {
                state,
                revision: revision.map(CString::new).transpose()?,
                timing,
            })
        })
    }
}

/// # Safety
/// Read is null or an owned monitor timing result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_monitor_read_free(read: *const MonitorRead) {
    if !read.is_null() {
        drop(unsafe { Box::from_raw(read.cast_mut()) });
    }
}

/// # Safety
/// Read is null or a live monitor timing result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_monitor_read_state(read: *const MonitorRead) -> ReadState {
    unsafe { read.as_ref() }.map_or(ReadState::Invalid, |read| read.state)
}

/// # Safety
/// Read is null or a live monitor timing result. The revision is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_monitor_read_revision(read: *const MonitorRead) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.revision.as_ref())
        .map_or(ptr::null(), |revision| revision.as_ptr())
}

/// # Safety
/// Read is null or a live monitor timing result. A non-null output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_monitor_read_timing(
    read: *const MonitorRead,
    output: *mut MonitorTimingValues,
) -> bool {
    let Some(timing) = unsafe { read.as_ref() }.and_then(|read| read.timing) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe {
        output.write(MonitorTimingValues {
            interval: timing.interval,
            timeout: timing.timeout,
        });
    }
    true
}
