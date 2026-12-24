// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a database variable, `sys/db`, in its own type. The
//! observation keeps the text of the device, and the range of the device gives
//! the type of that text.

use bigip_call::Problem;
use bigip_object::{Observation, Value, ValueRange, VariableValue};
use bigip_planner::variables::{DEFAULT, RANGE, VALUE};

use crate::field;

/// What only the file of the defaults says about a variable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Description {
    /// The text of F5 about the variable.
    pub text: Option<String>,
    /// Where the value applies, such as `common` or `local`. `ConfigSync` sends
    /// only a variable of `common`.
    pub realm: Option<String>,
}

/// The value in its type. A text that the range does not permit is
/// [`VariableValue::Outside`].
///
/// # Errors
/// The errors of [`field::value`] for the value or its range. An SCF gives no
/// range, and no source gives the value of a secret.
pub fn value(variable: &Observation) -> Result<VariableValue, Problem> {
    typed(variable, VALUE)
}

/// The default of the device in its type.
///
/// # Errors
/// As for [`value`].
pub fn default_value(variable: &Observation) -> Result<VariableValue, Problem> {
    typed(variable, DEFAULT)
}

/// The values that the device permits.
///
/// # Errors
/// The errors of [`field::value`] for the range.
pub fn range(variable: &Observation) -> Result<ValueRange, Problem> {
    let range = field::value(variable, RANGE)?.map(ToString::to_string);
    Ok(ValueRange::read(range.as_deref().unwrap_or_default()))
}

fn typed(variable: &Observation, name: &str) -> Result<VariableValue, Problem> {
    let Some(value) = field::value(variable, name)?.map(Value::to_string) else {
        return Ok(VariableValue::Unset);
    };
    Ok(range(variable)?.value(&value))
}
