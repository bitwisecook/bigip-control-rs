// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The typed value of a database variable.

use bigip_call::Error;
use bigip_object::{ValueRange, VariableValue};

use super::dynamic;
use super::sys::Db;

impl Db<'_> {
    /// The value in its type: a flag, a word, a number, an address, ports or
    /// text. [`Db::value`] gives the text of the device.
    ///
    /// # Errors
    /// The source does not give the value or its range, or the value is a
    /// secret.
    pub fn typed_value(&self) -> Result<VariableValue, Error> {
        dynamic::typed_value(self.0.0)
    }

    /// The default of the device in its type.
    ///
    /// # Errors
    /// As for [`Db::typed_value`].
    pub fn typed_default(&self) -> Result<VariableValue, Error> {
        dynamic::typed_default(self.0.0)
    }

    /// The values that the device permits.
    ///
    /// # Errors
    /// The source does not give the range.
    pub fn range(&self) -> Result<ValueRange, Error> {
        dynamic::permits(self.0.0)
    }
}
