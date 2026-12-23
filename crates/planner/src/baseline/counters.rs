// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Resets the counters of one object.
//!
//! The device keeps nothing of the old values, and no field shows that a
//! reset ran. So the step has no inverse, and it is never satisfied before it
//! runs.

use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::network_objects::full_path;
use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of a reset of counters.
pub const KIND: &str = "sys/counters/step";
/// The route of one reset command.
pub const ROUTE: &str = "route:tmsh-reset-stats:1";

/// A kind of object whose counters the SDK can read and reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Counted {
    /// A virtual server.
    Virtual,
    /// A pool.
    Pool,
    /// An iRule.
    Rule,
}

impl Counted {
    /// The kind of the object.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Virtual => "ltm/virtual",
            Self::Pool => "ltm/pool",
            Self::Rule => "ltm/rule",
        }
    }
}

/// A reset of the counters of one object on one device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterReset {
    /// The kind of the object.
    pub kind: Counted,
    /// The full path of the object. It is never a pattern.
    pub name: String,
}

/// Whether the device gives counters for the object. The values are not here,
/// because they change with the traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The device gives at least one counter for the object.
    pub counted: bool,
}

impl CounterReset {
    /// The reset that a key names.
    #[must_use]
    pub fn of(key: &ObjectRef) -> Option<Self> {
        let path = key.name.as_deref()?.strip_prefix('/')?;
        [Counted::Virtual, Counted::Pool, Counted::Rule]
            .into_iter()
            .find_map(|kind| {
                let name = path.strip_prefix(kind.kind())?;
                full_path(name).then(|| Self {
                    kind,
                    name: name.into(),
                })
            })
    }
}

impl DeviceStep for CounterReset {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        ObjectRef::new(
            Kind::new(KIND),
            &format!("/{}{}", self.kind.kind(), self.name),
        )
    }

    fn validate(&self) -> Result<(), Problem> {
        if full_path(&self.name) {
            return Ok(());
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.preview.path",
            "a reset of counters needs the full path of one object",
        ))
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        if !state.counted {
            return Err(incomplete(format!(
                "the device gives no counters for {} {}",
                self.kind.kind(),
                self.name
            )));
        }
        let members = match self.kind {
            Counted::Pool => " and of its members",
            Counted::Virtual | Counted::Rule => "",
        };
        Ok(Review::Change(format!(
            "the counters of {} {}{members} go to 0 on this device, and nothing brings the old values back; read them first if a report or an alarm needs them",
            self.kind.kind(),
            self.name
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_names_one_object_and_never_a_pattern() {
        for kind in [Counted::Virtual, Counted::Pool, Counted::Rule] {
            let reset = CounterReset {
                kind,
                name: "/Tenant/app/web".into(),
            };
            reset.validate().unwrap();
            assert_eq!(CounterReset::of(&reset.key()), Some(reset));
        }
        for name in ["/Common/*", "web", "/Common/web*", "/Common/a b", "", "/"] {
            let reset = CounterReset {
                kind: Counted::Virtual,
                name: name.into(),
            };
            assert!(reset.validate().is_err(), "{name}");
            assert_eq!(CounterReset::of(&reset.key()), None, "{name}");
        }
    }
}
