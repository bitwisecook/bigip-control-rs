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

use super::call::{CallHandle, wait, wait_for_request};
use super::connection::{DriverHandle, Drivers, ProvidersHandle, Raw, connection_of};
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
            Ok(ConnectedDriver::Rest(connection_of(driver)?))
        }
        DriverHandle::Adaptor(driver, Raw::Tmsh) => {
            Ok(ConnectedDriver::Tmsh(connection_of(driver)?))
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
        self.read_map(out, error, prepare, std::convert::identity)
    }

    /// Converts the worker's result to a C handle on the caller's thread.
    pub(super) fn read_map<T, R, U>(
        self,
        out: Out<'_, Option<Box<U>>>,
        error: ErrorOut<'_>,
        prepare: impl FnOnce() -> RawResult<R>,
        finish: impl FnOnce(T) -> U,
    ) -> u32
    where
        T: Send + 'static,
        R: FnOnce(&Session) -> RawResult<T> + Send + 'static,
    {
        self.run(
            out,
            error,
            prepare,
            |driver, providers, gate, read| read(&raw::session(driver, providers, gate)?),
            finish,
        )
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
        self.run(
            out,
            error,
            prepare,
            |driver, providers, gate, change| {
                change(raw::RawChanges::open(driver, providers, gate)?)
            },
            std::convert::identity,
        )
    }

    pub(super) fn run<T, R, U>(
        self,
        out: Out<'_, Option<Box<U>>>,
        error: ErrorOut<'_>,
        prepare: impl FnOnce() -> RawResult<R>,
        work: impl FnOnce(&ConnectedDriver, &Providers, &raw::Gate, R) -> RawResult<T> + Send + 'static,
        finish: impl FnOnce(T) -> U,
    ) -> u32
    where
        T: Send + 'static,
        R: Send + 'static,
    {
        reply(out, error, || {
            let driver = connected(self.driver.ok_or_else(|| invalid("missing driver"))?)?;
            let providers = providers(self.providers);
            let prepared = prepare()?;
            wait_for_request(self.call, move |gate| {
                Ok(work(&driver, &providers, gate, prepared))
            })?
            .map(finish)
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

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]
mod tests {
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    use bigip_control::{
        Call, Delivery,
        driver::tmsh::{
            TmshDriver,
            change::{Command, Verb, Writer},
        },
        record::{WAIT_CANCELLED, WAIT_TIMEOUT},
        transport::{Connection, HttpExchange, HttpReply, HttpRequest},
    };

    use super::*;
    use crate::control::call::{bigip_call_cancel, bigip_call_new};

    /// What the device does when a request has the method of a [`Peer`].
    #[derive(Clone, Copy)]
    enum Then {
        Cancel,
        Wait(Duration),
        Panic,
    }

    struct Peer {
        then: Then,
        at: &'static str,
        call: CallHandle,
        methods: Arc<Mutex<Vec<String>>>,
    }

    impl HttpExchange for Peer {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.methods.lock().unwrap().push(request.method.clone());
            if request.method == self.at {
                match self.then {
                    Then::Cancel => bigip_call_cancel(Some(&self.call)),
                    Then::Wait(time) => std::thread::sleep(time),
                    Then::Panic => panic!("a fault after the send"),
                }
            }
            let body = if request.path == "/mgmt/tm/cm/device" {
                r#"{"items":[{"selfDevice":true,"machineId":"lab"}]}"#
            } else {
                r#"{"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}"#
            };
            Ok(HttpReply {
                status: 200,
                headers: Vec::new(),
                body: body.into(),
            })
        }
    }

    /// Runs a change whose device does this at a request, and gives the error and if the
    /// change went out.
    fn failed(at: &'static str, then: Then, call: Option<&CallHandle>) -> (ErrorHandle, bool) {
        let methods = Arc::<Mutex<Vec<String>>>::default();
        let https = Connection::exchange(Peer {
            then,
            at,
            call: call.map_or_else(|| *bigip_call_new(0), Clone::clone),
            methods: methods.clone(),
        });
        let shell = Connection::shell_over_rest(&https).unwrap();
        let driver = DriverHandle::Adaptor(TmshDriver::new(shell).into(), Raw::Tmsh);
        drop(https);
        let on = On {
            driver: Some(&driver),
            providers: None,
            call,
        };
        let mut error = std::mem::MaybeUninit::uninit();
        let status = on.change(None, Some(&mut error), || {
            Ok(|changes| {
                let pool = "ltm pool".parse().map_err(argument)?;
                let delete = Command::new(Verb::Delete, pool).named("/Common/web");
                let failed =
                    |error: _| bigip_control_protocol::driver::tmsh::change_failure(&error).into();
                Writer::new(changes).run(&delete).map_err(failed)
            })
        });
        assert_eq!(status, FAILED);
        // SAFETY: a failure writes the error.
        let error = unsafe { error.assume_init() }.unwrap();
        // The worker drops its copy of the exchange when it stops.
        drop(driver);
        while Arc::strong_count(&methods) > 1 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let sent = methods
            .lock()
            .unwrap()
            .iter()
            .any(|method| method == "POST");
        (*error, sent)
    }

    fn expect(error: &ErrorHandle, code: Option<&str>, delivery: Delivery) {
        if let Some(code) = code {
            assert_eq!(error.code.to_str().unwrap(), code);
        }
        assert_eq!(error.delivery.to_str().unwrap(), delivery.as_str());
    }

    #[test]
    fn a_cancelled_change_is_not_sent_or_says_that_it_can_be() {
        for (at, limit, code, delivery) in [
            ("GET", 0, Some(WAIT_CANCELLED), Delivery::NotSent),
            // The reply of the device can come before the wait sees the cancel.
            ("POST", 0, None, Delivery::MaybeDelivered),
            ("GET", 30, Some(WAIT_TIMEOUT), Delivery::NotSent),
        ] {
            let then = if limit == 0 {
                Then::Cancel
            } else {
                Then::Wait(Duration::from_millis(limit.into()))
            };
            let (error, sent) = failed(at, then, Some(&bigip_call_new(limit)));
            expect(&error, code, delivery);
            assert_eq!(sent, delivery == Delivery::MaybeDelivered);
        }
    }

    #[test]
    fn a_fault_after_the_send_is_in_doubt() {
        for call in [None, Some(&*bigip_call_new(0))] {
            let (error, sent) = failed("POST", Then::Panic, call);
            assert!(sent);
            expect(&error, Some("bigip.c.panic"), Delivery::MaybeDelivered);
        }
        let (error, sent) = failed("GET", Then::Panic, None);
        assert!(!sent);
        expect(&error, Some("bigip.c.panic"), Delivery::NotSent);
    }
}
