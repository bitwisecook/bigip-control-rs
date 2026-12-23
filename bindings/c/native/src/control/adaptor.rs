// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor.

use std::ffi::c_char;

use bigip_control::blocking::{self, Drivers, Providers};

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::connection::{Drivers as DriversHandle, ProvidersHandle};
use super::device::DeviceHandle;
use super::error::{ErrorOut, invalid, status, text};
use super::run::{RunHandle, RunStatusHandle, RunStatuses};
use super::value::text_in;
/// An open adaptor.
pub struct AdaptorHandle(pub(super) blocking::Adaptor);

/// Opens an adaptor for the drivers of each authority. NULL providers keep
/// the journal in memory.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_open(
    drivers: Option<&DriversHandle>,
    providers: Option<&ProvidersHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<AdaptorHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let drivers = drivers.ok_or_else(|| invalid("missing drivers"))?;
        let drivers: Vec<(String, Drivers)> = drivers
            .0
            .iter()
            .map(|(a, d)| {
                let list: Vec<_> = d.iter().map(|(driver, _)| driver.clone()).collect();
                (a.clone(), Drivers::from(list))
            })
            .collect();
        let providers = providers.map_or_else(Providers::in_memory, |p| p.0.clone());
        let adaptor = wait(
            call,
            || None,
            move |_| {
                blocking::Adaptor::open(
                    drivers.iter().map(|(a, d)| (a.as_str(), d.clone())),
                    providers,
                )
            },
        )?;
        Ok(AdaptorHandle(adaptor))
    })
}

/// Frees an adaptor, and gives back the tokens of its logins. A device, a
/// transaction or a run that it gave stays usable. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_free(adaptor: Option<Box<AdaptorHandle>>) {
    if let Some(adaptor) = adaptor {
        adaptor.0.close();
    }
}

/// The device of an authority. No I/O.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_adaptor_device(
    adaptor: Option<&AdaptorHandle>,
    authority: *const c_char,
    out: Out<'_, Option<Box<DeviceHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        Ok(DeviceHandle {
            device: adaptor.0.device(authority)?,
            authority: text(authority),
        })
    })
}

/// Finds a run by its ID, from this or another process.
///
/// # Safety
/// The ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_adaptor_run(
    adaptor: Option<&AdaptorHandle>,
    id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?.0.clone();
        // SAFETY: the caller promises a readable string.
        let id = unsafe { text_in(id, "run ID") }?.to_owned();
        let run = wait(call, || None, move |_| adaptor.run(&id))?;
        Ok(RunHandle::new(run))
    })
}

/// Finds the durable run for a request ID.
///
/// # Safety
/// The request ID is a readable C string for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_adaptor_run_for_request(
    adaptor: Option<&AdaptorHandle>,
    request_id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?.0.clone();
        // SAFETY: the caller promises a readable string.
        let id = unsafe { text_in(request_id, "request ID") }?.to_owned();
        let run = wait(call, || None, move |_| adaptor.run_for_request(&id))?;
        Ok(RunHandle::new(run))
    })
}

/// Continues each run of the journal that has no final outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_recover(
    adaptor: Option<&AdaptorHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatuses>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?.0.clone();
        let statuses = wait(call, || None, move |call| adaptor.recover(call))?;
        Ok(RunStatuses(
            statuses.iter().map(RunStatusHandle::new).collect(),
        ))
    })
}
