// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    Problem,
    driver::tmsh::{
        change::{self as tmsh, ChangeTransport},
        query::{Output, Query},
    },
};
use bigip_control_protocol::driver::tmsh::{RestWriter, SshWriter};

use crate::{
    driver::Driver,
    ffi::{Out, OwnedText, reply},
    resolver::Resolver,
    rest::{RestOptions, connection},
    session::{SshOptions, ssh_connection},
};

/// A connection that can change a device. A [`Session`](crate::session::Session)
/// can only read.
pub struct Writer {
    device: Device,
    secrets: Option<Resolver>,
}

enum Device {
    Rest(Box<RestWriter>),
    Ssh(SshWriter),
}

pub type TmshWriter<'a> = tmsh::Writer<&'a (dyn ChangeTransport + 'a)>;

impl Writer {
    pub fn over_driver(driver: Driver, secrets: Option<&Resolver>) -> Result<Self, Problem> {
        Ok(Self::new(
            Device::Rest(Box::new(RestWriter::over(driver)?)),
            secrets,
        ))
    }

    pub fn read(&self, query: &Query) -> Result<Output, Problem> {
        match &self.device {
            Device::Rest(writer) => writer.read(query),
            Device::Ssh(writer) => writer.read(query),
        }
    }

    fn new(device: Device, secrets: Option<&Resolver>) -> Self {
        Self {
            device,
            secrets: secrets.cloned(),
        }
    }

    pub fn tmsh(&self) -> TmshWriter<'_> {
        let transport: &dyn ChangeTransport = match &self.device {
            Device::Rest(device) => &**device,
            Device::Ssh(connection) => connection,
        };
        self.filled(transport)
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
        let settings = unsafe { connection(options) }?;
        let device = RestWriter::connect_https(&settings)?;
        Ok(Writer::new(Device::Rest(Box::new(device)), secrets))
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
        Ok(Writer::new(
            Device::Ssh(SshWriter::new(connection)),
            secrets,
        ))
    })
}

/// Releases a writer. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_writer_free(_: Option<Box<Writer>>) {}
