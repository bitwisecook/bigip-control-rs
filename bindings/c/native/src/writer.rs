// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::ffi::c_char;

use bigip_control::{
    appliance::Appliance,
    managed::{NativeAppliance, SshConnection, tmsh},
    secret::{SecretField, SecretState},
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
pub enum Writer {
    Rest(Box<NativeAppliance>),
    Ssh(tmsh::Writer<SshConnection>),
    Driver(Box<Appliance<Driver>>),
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
        Ok(Writer::Rest(Box::new(match secrets {
            Some(secrets) => device.with_secrets(secrets.clone()),
            None => device,
        })))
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
        let writer = tmsh::Writer::new(unsafe { ssh_connection(options) }?);
        Ok(Writer::Ssh(match secrets {
            Some(secrets) => writer.with_secrets(secrets.clone()),
            None => writer,
        }))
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
        Ok(match writer {
            Writer::Rest(device) => device.write_secret(&field, &token),
            Writer::Ssh(writer) => writer.write_secret(&field, &token),
            Writer::Driver(device) => device.write_secret(&field, &token),
        }?)
    });
    match state.as_deref() {
        None => 0,
        Some(SecretState::Encrypted) => 1,
        Some(_) => 2,
    }
}
