// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use std::ffi::c_char;

use bigip_control::{
    appliance::Appliance,
    managed::{
        NativeAppliance, SshConnection, TmshTransport,
        tmsh::{self, ChangeTransport},
    },
    secret::{SecretField, SecretState},
    transport::Transport,
};

use crate::{
    driver::Driver,
    ffi::{Out, OwnedText, Result, reply, string},
    resolver::Resolver,
    rest::{RestOptions, connection},
    secrets::{TokenInput, answer},
    session::{SshOptions, ssh_connection},
};

/// A connection that can change a device. A [`Session`](crate::session::Session)
/// can only read.
pub struct Writer {
    device: Device,
    secrets: Option<Resolver>,
}

enum Device {
    Rest(Box<NativeAppliance>),
    Ssh(SshConnection),
    Driver(Box<Appliance<Driver>>),
}

/// A connection that can run each tmsh request.
pub trait Tmsh: TmshTransport + ChangeTransport {}

impl<T: TmshTransport + ChangeTransport> Tmsh for T {}

pub type TmshWriter<'a> = tmsh::Writer<&'a (dyn Tmsh + 'a)>;

impl Writer {
    pub fn over_driver(device: Appliance<Driver>, secrets: Option<&Resolver>) -> Self {
        Self::new(
            Device::Driver(Box::new(with_secrets(device, secrets))),
            secrets,
        )
    }

    fn new(device: Device, secrets: Option<&Resolver>) -> Self {
        Self {
            device,
            secrets: secrets.cloned(),
        }
    }

    pub fn tmsh(&self) -> TmshWriter<'_> {
        self.filled(match &self.device {
            Device::Rest(device) => &**device,
            Device::Ssh(connection) => connection,
            Device::Driver(device) => &**device,
        })
    }

    /// Gives a tmsh writer the resolver of this writer.
    fn filled<T: ChangeTransport>(&self, transport: T) -> tmsh::Writer<T> {
        let writer = tmsh::Writer::new(transport);
        match &self.secrets {
            Some(secrets) => writer.with_secrets(secrets.clone()),
            None => writer,
        }
    }
}

fn with_secrets<T: Transport>(device: Appliance<T>, secrets: Option<&Resolver>) -> Appliance<T> {
    match secrets {
        Some(secrets) => device.with_secrets(secrets.clone()),
        None => device,
    }
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_writer_open_rest(
    options: Option<&RestOptions>,
    secrets: Option<&Resolver>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Writer>> {
    reply(error, "REST writer failed", || {
        // SAFETY: the caller has the same obligation.
        let device = unsafe { connection(options) }?.connect_for_writes()?;
        Ok(Writer::new(
            Device::Rest(Box::new(with_secrets(device, secrets))),
            secrets,
        ))
    })
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_writer_open_ssh(
    options: Option<&SshOptions>,
    secrets: Option<&Resolver>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Writer>> {
    reply(error, "SSH writer failed", || {
        // SAFETY: the caller has the same obligation.
        let connection = unsafe { ssh_connection(options) }?;
        Ok(Writer::new(Device::Ssh(connection), secrets))
    })
}

/// Releases a writer. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_writer_free(_: Option<Box<Writer>>) {}

#[repr(C)]
pub struct FieldInput {
    component: *const c_char,
    object: *const c_char,
    field: *const c_char,
}

impl FieldInput {
    /// # Safety
    /// Each non-null string must be a readable C string.
    unsafe fn field(&self) -> Result<SecretField> {
        // SAFETY: the caller has the same obligation.
        let text = |field| unsafe { string(field) };
        Ok(SecretField::new(
            text(self.component)?.parse()?,
            text(self.object)?,
            text(self.field)?,
        )?)
    }
}

/// Returns zero if the write fails.
///
/// # Safety
/// Each non-null string of the field and the token must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_write_secret(
    writer: Option<&Writer>,
    field: Option<&FieldInput>,
    token: Option<&TokenInput>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> u32 {
    let state = answer(reason, error, || {
        let writer = writer.ok_or("missing writer")?;
        // SAFETY: the caller has the same obligation.
        let field = unsafe { field.ok_or("missing field for a secret")?.field() }?;
        // SAFETY: the caller has the same obligation.
        let token = unsafe { token.ok_or("missing secret token")?.token() }?;
        Ok(match &writer.device {
            Device::Rest(device) => device.write_secret(&field, &token),
            Device::Ssh(connection) => writer.filled(connection).write_secret(&field, &token),
            Device::Driver(device) => device.write_secret(&field, &token),
        }?)
    });
    match state.as_deref() {
        None => 0,
        Some(SecretState::Encrypted) => 1,
        Some(_) => 2,
    }
}
