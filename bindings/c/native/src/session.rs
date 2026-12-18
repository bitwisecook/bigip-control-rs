// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, NulError, c_char},
    ptr,
};

use bigip_control::managed::{
    MonitorPolicy, ObjectPath, ReadSession, SshConnection,
    ltm::{self, LtmRead, LtmReader, MonitorTiming, PoolReadback},
};

use crate::{
    archive::{ArchiveRead, ReadState, read_fields},
    endpoint::Endpoint,
    ffi::{Out, OwnedText, Result, borrowed, reply, string, write_view},
    object::object_id,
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
    pub reader: ReadSession,
    pub authority: String,
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_ssh(
    options: Option<&SshOptions>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Session>> {
    reply(error, "SSH session failed", || {
        // SAFETY: the caller has the same obligation.
        let connection = unsafe { ssh_connection(options) }?;
        let authority = connection.host.clone();
        let reader = ReadSession::open(connection)?;
        Ok(Session { reader, authority })
    })
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
pub unsafe fn ssh_connection(options: Option<&SshOptions>) -> Result<SshConnection> {
    let options = options.ok_or("missing SSH options")?;
    // SAFETY: each string in the options is null or a readable C string.
    let text = |field| unsafe { string(field) };
    Ok(SshConnection {
        host: text(options.host)?.into(),
        username: text(options.username)?.into(),
        password: text(options.password)?.into(),
        known_hosts: text(options.known_hosts)?.into(),
        port: if options.port == 0 { 22 } else { options.port },
    })
}

/// Releases a session. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_session_free(_: Option<Box<Session>>) {}

/// # Safety
/// A non-null kind and name must be readable C strings. Non-null fields must contain
/// `field_count` pointers, each null or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_read_object(
    session: Option<&Session>,
    kind: *const c_char,
    name: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    error: Out<'_, OwnedText>,
) -> Option<Box<ArchiveRead>> {
    reply(error, "managed observation failed", || {
        let session = session.ok_or("missing managed session")?;
        // SAFETY: the caller passes null or a readable C string.
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        // SAFETY: the caller passes null or a readable C string.
        let kind = unsafe { string(kind) }?;
        let id = object_id(&path, kind, &session.authority)?;
        // SAFETY: the caller passes null or `field_count` strings.
        let projection = unsafe { read_fields(fields, field_count) }?;
        session.reader.observe(None, &id, &projection)?.try_into()
    })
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

impl PoolMembers {
    fn from_read<T>(
        result: LtmRead<T>,
        parts: impl FnOnce(T) -> (Vec<ltm::PoolMember>, Option<MonitorPolicy>),
    ) -> Result<Self> {
        let (state, revision, value) = read_parts(result);
        let (members, policy) = value.map_or_else(|| (Vec::new(), None), parts);
        let entries = members
            .into_iter()
            .map(|member| {
                Ok((
                    CString::new(member.name)?,
                    member.endpoint.map(Endpoint::try_from).transpose()?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            state,
            revision: revision.map(CString::new).transpose()?,
            entries,
            policy: policy.map(PoolPolicy::try_from).transpose()?,
        })
    }
}

impl TryFrom<MonitorPolicy> for PoolPolicy {
    type Error = NulError;

    fn try_from(value: MonitorPolicy) -> std::result::Result<Self, NulError> {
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
            .collect::<std::result::Result<_, _>>()?;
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
/// A non-null name must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_pool_members(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<PoolMembers>> {
    // SAFETY: the caller has the same obligation.
    unsafe {
        read_ltm(session, name, error, |ltm, path| {
            PoolMembers::from_read(ltm.pool_members(path)?, |members| (members, None))
        })
    }
}

/// # Safety
/// A non-null name must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_pool_configuration(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<PoolMembers>> {
    // SAFETY: the caller has the same obligation.
    unsafe {
        read_ltm(session, name, error, |ltm, path| {
            PoolMembers::from_read(
                ltm.pool_configuration(path)?,
                |PoolReadback {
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

/// # Safety
/// A non-null name must be a readable C string.
unsafe fn read_ltm<T>(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
    read: impl FnOnce(&LtmReader<'_>, &ObjectPath) -> Result<T>,
) -> Option<Box<T>> {
    reply(error, "managed LTM read failed", || {
        let session = session.ok_or("missing managed session")?;
        // SAFETY: the caller has the same obligation.
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        read(&session.reader.ltm(&session.authority), &path)
    })
}

/// Releases a pool read. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_members_free(_: Option<Box<PoolMembers>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_members_state(read: Option<&PoolMembers>) -> ReadState {
    read.map_or(ReadState::Invalid, |read| read.state)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_members_revision(read: Option<&PoolMembers>) -> *const c_char {
    borrowed(read.and_then(|read| read.revision.as_ref()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_members_count(read: Option<&PoolMembers>) -> usize {
    read.map_or(0, |read| read.entries.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_members_at(
    read: Option<&PoolMembers>,
    index: usize,
    output: Out<'_, PoolMember>,
) -> bool {
    let entry = read.and_then(|read| read.entries.get(index));
    write_view(
        output,
        entry.map(|(name, endpoint)| PoolMember {
            name: name.as_ptr(),
            endpoint: endpoint.as_ref().map_or(ptr::null(), ptr::from_ref),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_monitor_policy(
    read: Option<&PoolMembers>,
    output: Out<'_, PoolMonitorPolicy>,
) -> bool {
    let policy = read.and_then(|read| read.policy.as_ref());
    write_view(
        output,
        policy.map(|policy| PoolMonitorPolicy {
            mode: policy.mode,
            minimum: policy.minimum,
            monitor_count: policy.monitors.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_pool_monitor_at(read: Option<&PoolMembers>, index: usize) -> *const c_char {
    borrowed(
        read.and_then(|read| read.policy.as_ref())
            .and_then(|policy| policy.monitors.get(index)),
    )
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

impl TryFrom<ltm::VirtualReadback> for VirtualConfiguration {
    type Error = Box<dyn std::error::Error>;

    fn try_from(value: ltm::VirtualReadback) -> Result<Self> {
        Ok(Self {
            destination: value.destination.try_into()?,
            pool: value
                .pool
                .map(|pool| CString::new(pool.to_string()))
                .transpose()?,
            rules: value
                .rules
                .into_iter()
                .map(|rule| CString::new(rule.to_string()))
                .collect::<std::result::Result<_, _>>()?,
        })
    }
}

#[repr(C)]
pub struct VirtualConfigurationView {
    destination: *const Endpoint,
    pool: *const c_char,
    rule_count: usize,
}

/// # Safety
/// A non-null name must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_virtual_configuration(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<VirtualRead>> {
    // SAFETY: the caller has the same obligation.
    unsafe {
        read_ltm(session, name, error, |ltm, path| {
            let (state, revision, value) = read_parts(ltm.virtual_configuration(path)?);
            Ok(VirtualRead {
                state,
                configuration: value.map(VirtualConfiguration::try_from).transpose()?,
                revision: revision.map(CString::new).transpose()?,
            })
        })
    }
}

/// Releases a virtual server read. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_virtual_read_free(_: Option<Box<VirtualRead>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_virtual_read_state(read: Option<&VirtualRead>) -> ReadState {
    read.map_or(ReadState::Invalid, |read| read.state)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_virtual_read_revision(read: Option<&VirtualRead>) -> *const c_char {
    borrowed(read.and_then(|read| read.revision.as_ref()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_virtual_read_configuration(
    read: Option<&VirtualRead>,
    output: Out<'_, VirtualConfigurationView>,
) -> bool {
    let configuration = read.and_then(|read| read.configuration.as_ref());
    write_view(
        output,
        configuration.map(|value| VirtualConfigurationView {
            destination: &raw const value.destination,
            pool: borrowed(value.pool.as_ref()),
            rule_count: value.rules.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_virtual_read_rule_at(
    read: Option<&VirtualRead>,
    index: usize,
) -> *const c_char {
    borrowed(
        read.and_then(|read| read.configuration.as_ref())
            .and_then(|value| value.rules.get(index)),
    )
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
/// A non-null name must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_monitor_timing(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<MonitorRead>> {
    // SAFETY: the caller has the same obligation.
    unsafe {
        read_ltm(session, name, error, |ltm, path| {
            let (state, revision, timing) = read_parts(ltm.monitor_timing(path)?);
            Ok(MonitorRead {
                state,
                revision: revision.map(CString::new).transpose()?,
                timing,
            })
        })
    }
}

/// Releases a monitor read. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_monitor_read_free(_: Option<Box<MonitorRead>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_monitor_read_state(read: Option<&MonitorRead>) -> ReadState {
    read.map_or(ReadState::Invalid, |read| read.state)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_monitor_read_revision(read: Option<&MonitorRead>) -> *const c_char {
    borrowed(read.and_then(|read| read.revision.as_ref()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_monitor_read_timing(
    read: Option<&MonitorRead>,
    output: Out<'_, MonitorTimingValues>,
) -> bool {
    let timing = read.and_then(|read| read.timing);
    write_view(
        output,
        timing.map(|timing| MonitorTimingValues {
            interval: timing.interval,
            timeout: timing.timeout,
        }),
    )
}
