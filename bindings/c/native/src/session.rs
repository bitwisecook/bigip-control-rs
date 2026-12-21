// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, NulError, c_char},
    ptr,
};

use bigip_conf_tree::value::{Destination, ObjectPath};
use bigip_control::{
    estate::lifecycle::Observation, projection::MonitorPolicy, transport::ssh::SshConnection,
};
use bigip_control_protocol::adaptor::session::Session as Reader;
use serde::Deserialize;
use serde_json::{Map, Value};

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
    pub reader: Reader,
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
        let reader = Reader::open_ssh(connection);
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

/// A pool member as the view reader gives it.
#[derive(Deserialize)]
struct MemberFields {
    name: String,
    endpoint: Option<String>,
}

/// A monitor policy as the view reader gives it.
#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum PolicyFields {
    Inherit,
    Disabled,
    AllOf {
        monitors: Vec<String>,
    },
    AtLeast {
        minimum: usize,
        monitors: Vec<String>,
    },
}

impl PolicyFields {
    fn into_policy(self, owner: &ObjectPath) -> Result<MonitorPolicy> {
        let qualify = |names: Vec<String>| linked(owner, &names);
        Ok(match self {
            Self::Inherit => MonitorPolicy::Inherit,
            Self::Disabled => MonitorPolicy::Disabled,
            Self::AllOf { monitors } if !monitors.is_empty() => {
                MonitorPolicy::AllOf(qualify(monitors)?)
            }
            Self::AtLeast { minimum, monitors } if (1..=monitors.len()).contains(&minimum) => {
                MonitorPolicy::AtLeast {
                    minimum,
                    monitors: qualify(monitors)?,
                }
            }
            _ => return Err("the monitor policy is not valid".into()),
        })
    }
}

impl PoolMembers {
    fn read(session: &Session, path: &ObjectPath, with_policy: bool) -> Result<Self> {
        let fields: &[&str] = if with_policy {
            &["member_endpoints", "monitor_policy"]
        } else {
            &["member_endpoints"]
        };
        let (state, revision, value) = observe(session, "ltm/pool", path, fields)?;
        let (entries, policy) = match value {
            Some(mut value) => {
                let members: Vec<MemberFields> = take(&mut value, "member_endpoints")?;
                let entries = members
                    .into_iter()
                    .map(|member| {
                        let endpoint = member.endpoint.as_deref().map(Destination::parse);
                        let endpoint = endpoint.transpose()?.map(Endpoint::try_from);
                        Ok((CString::new(member.name)?, endpoint.transpose()?))
                    })
                    .collect::<Result<_>>()?;
                let policy = if with_policy {
                    let fields: PolicyFields = take(&mut value, "monitor_policy")?;
                    Some(PoolPolicy::try_from(fields.into_policy(path)?)?)
                } else {
                    None
                };
                (entries, policy)
            }
            None => (Vec::new(), None),
        };
        Ok(Self {
            state,
            revision,
            entries,
            policy,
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
        read_typed(session, name, error, |session, path| {
            PoolMembers::read(session, path, false)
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
        read_typed(session, name, error, |session, path| {
            PoolMembers::read(session, path, true)
        })
    }
}

/// The state, the revision and the fields of one observation.
type Read = (ReadState, Option<CString>, Option<Map<String, Value>>);

/// The state, the revision and the fields of one observation of `fields`.
fn observe(session: &Session, kind: &str, path: &ObjectPath, fields: &[&str]) -> Result<Read> {
    let id = object_id(path, kind, &session.authority)?;
    let projection = fields
        .iter()
        .map(|field| ((*field).to_owned(), Value::Null));
    let observation = session
        .reader
        .observe(None, &id, &Value::Object(projection.collect()))?;
    let (state, revision, value) = match observation {
        Observation::Present {
            revision, value, ..
        } => {
            let Value::Object(value) = value else {
                return Err("the observation has no fields".into());
            };
            (ReadState::Present, Some(revision), Some(value))
        }
        Observation::VersionedAbsent { revision } => {
            (ReadState::VersionedAbsent, Some(revision), None)
        }
        Observation::Absent => (ReadState::Absent, None, None),
        Observation::Unknown => (ReadState::Unknown, None, None),
    };
    Ok((state, revision.map(CString::new).transpose()?, value))
}

/// Takes one field of an observation, as type `T`.
fn take<T: serde::de::DeserializeOwned>(value: &mut Map<String, Value>, field: &str) -> Result<T> {
    let field = value
        .remove(field)
        .ok_or_else(|| format!("the observation omitted {field}"))?;
    Ok(serde_json::from_value(field)?)
}

/// The full paths of names that `owner` gives.
fn linked(owner: &ObjectPath, names: &[String]) -> Result<Vec<ObjectPath>> {
    names
        .iter()
        .map(|name| Ok(owner.qualify_reference(name)?))
        .collect()
}

/// # Safety
/// A non-null name must be a readable C string.
unsafe fn read_typed<T>(
    session: Option<&Session>,
    name: *const c_char,
    error: Out<'_, OwnedText>,
    read: impl FnOnce(&Session, &ObjectPath) -> Result<T>,
) -> Option<Box<T>> {
    reply(error, "managed LTM read failed", || {
        let session = session.ok_or("missing managed session")?;
        // SAFETY: the caller has the same obligation.
        let path = ObjectPath::parse_qualified(unsafe { string(name) }?)?;
        read(session, &path)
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

impl VirtualConfiguration {
    fn read(path: &ObjectPath, mut value: Map<String, Value>) -> Result<Self> {
        let destination: String = take(&mut value, "destination")?;
        let pool: Option<String> = take(&mut value, "pool")?;
        let rules: Vec<String> = take(&mut value, "rule_paths")?;
        Ok(Self {
            destination: Destination::parse(&destination)?.try_into()?,
            pool: pool
                .map(|pool| -> Result<_> {
                    Ok(CString::new(path.qualify_reference(&pool)?.to_string())?)
                })
                .transpose()?,
            rules: linked(path, &rules)?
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
        read_typed(session, name, error, |session, path| {
            let fields = ["destination", "pool", "rule_paths"];
            let (state, revision, value) = observe(session, "ltm/virtual", path, &fields)?;
            Ok(VirtualRead {
                state,
                configuration: value
                    .map(|value| VirtualConfiguration::read(path, value))
                    .transpose()?,
                revision,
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
    timing: Option<MonitorTimingValues>,
}

#[derive(Clone, Copy)]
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
        read_typed(session, name, error, |session, path| {
            let fields = ["interval", "timeout"];
            let (state, revision, value) = observe(session, "ltm/monitor/tcp", path, &fields)?;
            let timing = value
                .map(|mut value| -> Result<_> {
                    Ok(MonitorTimingValues {
                        interval: take(&mut value, "interval")?,
                        timeout: take(&mut value, "timeout")?,
                    })
                })
                .transpose()?;
            Ok(MonitorRead {
                state,
                revision,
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
    write_view(output, timing)
}
