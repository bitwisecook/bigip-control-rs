// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer: one typed operation on a driver, without an adaptor.

use std::panic::{AssertUnwindSafe, catch_unwind};

use bigip_control::{Class, Error as CoreError, Problem, blocking::Providers};
use bigip_control_protocol::{
    ConnectedDriver, Failure,
    adaptor::{raw, session::Session},
};

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::connection::{DriverHandle, Drivers, ProvidersHandle, Raw};
use super::error::{ErrorHandle, ErrorOut, FAILED, OK, invalid};

/// Why a raw operation failed. Each reason becomes one error of the taxonomy.
pub enum RawError {
    Core(CoreError),
    Failed(Box<Failure>),
}

impl From<CoreError> for RawError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}

impl From<Failure> for RawError {
    fn from(failure: Failure) -> Self {
        Self::Failed(Box::new(failure))
    }
}

impl From<bigip_control_protocol::ReadError> for RawError {
    fn from(error: bigip_control_protocol::ReadError) -> Self {
        Failure::from(error).into()
    }
}

impl From<RawError> for ErrorHandle {
    fn from(error: RawError) -> Self {
        match error {
            RawError::Core(error) => Self::from(&error),
            RawError::Failed(failure) => match serde_json::to_value(&*failure) {
                Ok(record) => Self::of_record(&record),
                Err(error) => Self::from(&invalid(error.to_string())),
            },
        }
    }
}

pub type RawResult<T> = Result<T, RawError>;

/// An argument from C that is not correct.
pub fn argument(error: impl std::fmt::Display) -> RawError {
    RawError::Core(invalid(error.to_string()))
}

/// Writes the value or the error, and returns the status. A panic must not go into C.
fn reply<T>(
    out: Out<'_, Option<Box<T>>>,
    error: ErrorOut<'_>,
    work: impl FnOnce() -> RawResult<T>,
) -> u32 {
    let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
        Err(RawError::Core(
            Problem::new(Class::Internal, "bigip.c.panic", "a fault in the library").into(),
        ))
    });
    let (value, failure) = match result {
        Ok(value) => (Some(Box::new(value)), None),
        Err(failure) => (None, Some(Box::new(ErrorHandle::from(failure)))),
    };
    let status = if failure.is_none() { OK } else { FAILED };
    if let Some(out) = out {
        out.write(value);
    }
    if let Some(error) = error {
        error.write(failure);
    }
    status
}

/// The arguments that each raw function has.
pub struct On<'a> {
    pub driver: Option<&'a DriverHandle>,
    pub providers: Option<&'a ProvidersHandle>,
    pub call: Option<&'a CallHandle>,
}

fn providers(providers: Option<&ProvidersHandle>) -> Providers {
    providers.map_or_else(Providers::in_memory, |p| p.0.clone())
}

pub(super) fn connected(driver: &DriverHandle) -> Result<ConnectedDriver, CoreError> {
    match driver {
        DriverHandle::Adaptor(driver, Raw::Rest) => {
            Ok(ConnectedDriver::Rest(driver.connection().clone()))
        }
        DriverHandle::Adaptor(driver, Raw::Tmsh) => {
            Ok(ConnectedDriver::Tmsh(driver.connection().clone()))
        }
        _ => Err(invalid("only a REST or tmsh driver has raw operations")),
    }
}

impl On<'_> {
    /// Runs one read. `prepare` takes the arguments of the caller before the read can
    /// move to another thread.
    pub fn read<T, R>(
        self,
        out: Out<'_, Option<Box<T>>>,
        error: ErrorOut<'_>,
        prepare: impl FnOnce() -> RawResult<R>,
    ) -> u32
    where
        T: Send + 'static,
        R: FnOnce(&Session) -> RawResult<T> + Send + 'static,
    {
        self.run(out, error, prepare, |driver, providers, call, read| {
            read(&raw::session(driver, providers, call)?)
        })
    }

    /// Runs one tmsh change.
    pub fn change<T, R>(
        self,
        out: Out<'_, Option<Box<T>>>,
        error: ErrorOut<'_>,
        prepare: impl FnOnce() -> RawResult<R>,
    ) -> u32
    where
        T: Send + 'static,
        R: FnOnce(raw::RawChanges) -> RawResult<T> + Send + 'static,
    {
        self.run(out, error, prepare, |driver, providers, call, change| {
            change(raw::RawChanges::open(driver, providers, call)?)
        })
    }

    fn run<T, R>(
        self,
        out: Out<'_, Option<Box<T>>>,
        error: ErrorOut<'_>,
        prepare: impl FnOnce() -> RawResult<R>,
        work: impl FnOnce(&ConnectedDriver, &Providers, &bigip_control::Call, R) -> RawResult<T>
        + Send
        + 'static,
    ) -> u32
    where
        T: Send + 'static,
        R: Send + 'static,
    {
        reply(out, error, || {
            let driver = connected(self.driver.ok_or_else(|| invalid("missing driver"))?)?;
            let providers = providers(self.providers);
            let prepared = prepare()?;
            wait(
                self.call,
                || None,
                move |call| Ok(work(&driver, &providers, call, prepared)),
            )?
        })
    }
}

/// Runs a read of a connected estate, which has one driver for each authority.
pub fn estate<T, R>(
    drivers: Option<&Drivers>,
    shared: Option<&ProvidersHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<T>>>,
    error: ErrorOut<'_>,
    prepare: impl FnOnce() -> RawResult<R>,
) -> u32
where
    T: Send + 'static,
    R: FnOnce(std::collections::BTreeMap<String, ConnectedDriver>, &Providers) -> RawResult<T>
        + Send
        + 'static,
{
    reply(out, error, || {
        let drivers = drivers
            .ok_or_else(|| invalid("missing drivers"))?
            .connected()?;
        let providers = providers(shared);
        let read = prepare()?;
        wait(call, || None, move |_| Ok(read(drivers, &providers)))?
    })
}
