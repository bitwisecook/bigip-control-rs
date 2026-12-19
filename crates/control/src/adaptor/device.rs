// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A device, in the async form.

use crate::blocking::{self, Place};
use crate::pool;
use bigip_adaptor::{Read, View};
use bigip_call::{Call, Error};
use bigip_object::ObjectRef;
use std::sync::{Arc, Mutex};

use super::Transaction;

/// One device, in the async form.
#[derive(Clone, Debug)]
pub struct Device(pub(super) blocking::Device);

impl Device {
    /// Loads objects.
    ///
    /// # Errors
    /// As [`blocking::Device::load`].
    pub async fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        let read = read.into();
        if self.0.place() == Place::Caller {
            return self.0.load(call, read);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.load(&call, read)).await
    }

    /// The key of a kind that the program does not know. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::key`].
    pub fn key(&self, kind: &str, path: &str) -> Result<ObjectRef, Error> {
        self.0.key(kind, path)
    }

    /// A transaction. No I/O.
    #[must_use]
    pub fn transaction(&self, request_id: Option<&str>) -> Transaction {
        Transaction(Arc::new(Mutex::new(self.0.transaction(request_id))))
    }

    /// Records ownership claims of existing objects, with no change to their
    /// fields.
    ///
    /// # Errors
    /// As [`blocking::Device::adopt`].
    pub async fn adopt(
        &self,
        call: &Call,
        keys: Vec<ObjectRef>,
        adoption: blocking::Adoption,
        expected: Option<View>,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.adopt(&call, &keys, &adoption, expected.as_ref())).await
    }

    /// The ownership claim of each key. Reads the store only.
    ///
    /// # Errors
    /// As [`blocking::Device::claims`].
    pub fn claims(&self, keys: &[ObjectRef]) -> Result<Vec<Option<bigip_execution::Claim>>, Error> {
        self.0.claims(keys)
    }

    /// Ends the management of objects by their owner.
    ///
    /// # Errors
    /// As [`blocking::Device::relinquish`].
    pub fn relinquish(
        &self,
        keys: &[ObjectRef],
        adoption: &blocking::Adoption,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        self.0.relinquish(keys, adoption)
    }
}
