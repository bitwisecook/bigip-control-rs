// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{Class, Delivery, Problem, Report, RetryClass};

/// A read failure exposed by the language bindings.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReadError {
    #[error("the snapshot belongs to another device or build: {0}")]
    WrongDevice(String),
    #[error("{operation} needs {driver}")]
    Unsupported {
        operation: &'static str,
        driver: &'static str,
    },
    #[error("the driver is bound to a different writer")]
    WrongWriter,
    #[error(transparent)]
    Driver(Box<Problem>),
    #[error("invalid {subject}")]
    Invalid {
        subject: &'static str,
        #[source]
        reason: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl From<Problem> for ReadError {
    fn from(problem: Problem) -> Self {
        Self::Driver(Box::new(problem))
    }
}

impl ReadError {
    #[must_use]
    pub fn is_wrong_device(&self) -> bool {
        matches!(self, Self::WrongDevice(_))
    }

    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            Self::Driver(problem) => match problem.class {
                Class::NotFound | Class::Denied | Class::Unauthenticated | Class::Refused => {
                    Some(problem.class)
                }
                Class::Unavailable | Class::Exhausted => Some(Class::Exhausted),
                _ => None,
            },
            _ => None,
        }
    }

    /// The class name used by the native Python read exception.
    #[must_use]
    pub fn wire_class(&self) -> Option<&'static str> {
        if matches!(self, Self::Driver(problem) if matches!(problem.code.as_str(), "bigip.driver.failed" | "bigip.transport.failed" | "bigip.transport.request"))
        {
            return None;
        }
        match self.class()? {
            Class::NotFound => Some("NotFound"),
            Class::Denied => Some("Denied"),
            Class::Unauthenticated => Some("Unauthenticated"),
            Class::Refused => Some("Rejected"),
            Class::Exhausted => Some("Busy"),
            _ => None,
        }
    }

    #[must_use]
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            Self::Driver(problem) => Some(problem.delivery),
            Self::WrongDevice(_) => Some(Delivery::Answered),
            _ => None,
        }
    }
}

impl From<ReadError> for Problem {
    fn from(error: ReadError) -> Self {
        let (class, delivery) = match error {
            ReadError::Driver(problem) => return *problem,
            ReadError::WrongDevice(_) => {
                return Self::new(
                    Class::Integrity,
                    "bigip.device.identity-changed",
                    error.to_string(),
                )
                .delivered(Delivery::Answered);
            }
            ReadError::Unsupported { .. } => (Class::Unsupported, Delivery::NotSent),
            ReadError::WrongWriter => (Class::Integrity, Delivery::NotSent),
            ReadError::Invalid { .. } => (Class::Invalid, Delivery::MaybeDelivered),
        };
        Self::new(class, "bigip.read.failed", Report::new(&error).to_string())
            .step(RetryClass::Read)
            .delivered(delivery)
    }
}
