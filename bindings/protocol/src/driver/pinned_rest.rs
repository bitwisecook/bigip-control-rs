// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The original REST exchange and identity retained by a binding read handle.

use crate::ReadError;
use bigip_control::{Call, Class, DeviceIdentity, Problem};
use bigip_driver_rest::RestDriver;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

use crate::adaptor::session::Session;

pub(crate) struct RestBinding {
    wire: Box<dyn HttpExchange>,
    identity: DeviceIdentity,
}

impl RestBinding {
    pub(crate) fn connect(wire: impl HttpExchange + 'static) -> Result<Self, ReadError> {
        let identity = PinnedExchange(&wire).read("REST session", |exchange, call| {
            RestDriver::new(exchange).appliance_identity(call)
        })?;
        Ok(Self {
            wire: Box::new(wire),
            identity,
        })
    }

    pub(crate) fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    pub(crate) fn read<T>(
        &self,
        subject: &str,
        read: impl FnOnce(&PinnedExchange<'_>, &DeviceIdentity, &Call) -> Result<T, Problem>,
    ) -> Result<T, ReadError> {
        PinnedExchange(self.wire.as_ref())
            .read(subject, |wire, call| read(wire, &self.identity, call))
    }
}

pub(crate) fn read_pinned<T>(
    session: &Session,
    operation: &'static str,
    subject: &str,
    read: impl FnOnce(&PinnedExchange<'_>, &DeviceIdentity, &Call) -> Result<T, Problem>,
) -> Result<T, ReadError> {
    session.rest(operation)?.read(subject, read)
}

pub(crate) struct PinnedExchange<'a>(&'a dyn HttpExchange);

impl PinnedExchange<'_> {
    fn read<T>(
        self,
        subject: &str,
        read: impl FnOnce(&Self, &Call) -> Result<T, Problem>,
    ) -> Result<T, ReadError> {
        read(&self, &Call::new()).map_err(|mut problem| {
            if problem.code == "bigip.device.identity-changed" {
                return ReadError::WrongDevice(subject.into());
            }
            if matches!(problem.class, Class::Denied | Class::Unauthenticated)
                && let Some(message) = problem.native.text.take()
            {
                problem.message = message;
            }
            problem.into()
        })
    }
}

impl HttpExchange for PinnedExchange<'_> {
    fn page_path(&self, link: &str) -> Option<String> {
        self.0.page_path(link)
    }

    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        call.check()?;
        self.0.exchange(call, request)
    }
}

#[cfg(test)]
mod tests {
    use bigip_control::Delivery;

    use super::*;
    use crate::{Code, Failure};

    struct RefusesRequest;

    impl HttpExchange for RefusesRequest {
        fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
            Err(Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "callback rejected the request",
            ))
        }
    }

    #[test]
    fn callback_read_failure_preserves_class_and_delivery() {
        let Err(error) = RestBinding::connect(RefusesRequest) else {
            panic!("the callback unexpectedly accepted the request");
        };
        assert_eq!(error.delivery(), Some(Delivery::NotSent));

        let failure = Failure::from(error);
        assert_eq!(failure.code, Code::DriverError);
        assert_eq!(failure.record()["class"], "invalid");
        assert_eq!(failure.record()["delivery"], "not-sent");
        assert!(failure.message.contains("callback rejected the request"));
    }
}
