// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Classification of observed configuration objects from affirmative source evidence.

use bigip_object::{FieldState, Observation, Origin, Presence, Provenance, Value};

/// Evidence for the classification of an object in one observation.
///
/// Classification describes the object. Authorization and management ownership
/// remain separate decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Classification<'a> {
    /// This kind's observed marker identifies a system object.
    System(Evidence<'a>),
    /// This kind's observed marker identifies an object outside the system set.
    User(Evidence<'a>),
    /// The available evidence does not establish either class.
    Unknown,
}

/// The native marker and its observed source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence<'a> {
    field: &'static str,
    provenance: &'a Provenance,
}

impl<'a> Evidence<'a> {
    /// The catalogue name of the marker.
    #[must_use]
    pub fn field(self) -> &'static str {
        self.field
    }

    /// The source and revision that supplied the explicit marker.
    #[must_use]
    pub fn provenance(self) -> &'a Provenance {
        self.provenance
    }
}

impl<'a> Classification<'a> {
    /// Classifies a record using its explicit marker and the kind's semantics.
    ///
    /// The supported marker is `built-in` on `security/log/profile`.
    /// Conflicting, missing, opaque, defaulted and inherited values leave the
    /// classification unknown. The source and scope are those of this record.
    ///
    /// # Examples
    ///
    /// ```
    /// use bigip_adaptor::inventory::Classification;
    /// use bigip_object::{FieldState, Kind, ObjectRef, Observation, Provenance};
    ///
    /// let key = ObjectRef::new(Kind::new("security/log/profile"), "/Common/logger");
    /// let mut record = Observation::present("east", key, Provenance {
    ///     source: "rest".into(), revision: Some(12), complete: false,
    /// });
    /// record.fields.insert("built-in".into(), FieldState::explicit(true));
    /// assert!(matches!(Classification::of(&record), Classification::System(_)));
    /// ```
    #[must_use]
    pub fn of(record: &'a Observation) -> Self {
        if record.presence != Presence::Present
            || record.key.kind.as_str() != "security log profile"
            || record.key.parent.is_some()
        {
            return Self::Unknown;
        }
        let field = "built-in";
        if record
            .differences
            .get(field)
            .is_some_and(|differences| !differences.is_empty())
        {
            return Self::Unknown;
        }
        let Some(FieldState::Known {
            value,
            origin: Origin::Explicit,
        }) = record.fields.get(field)
        else {
            return Self::Unknown;
        };
        let built_in = match value {
            Value::Flag(built_in) => *built_in,
            Value::Text(marker) if &**marker == "enabled" => true,
            Value::Text(marker) if &**marker == "disabled" => false,
            _ => return Self::Unknown,
        };
        let evidence = Evidence {
            field,
            provenance: record.source_of(field),
        };
        if built_in {
            Self::System(evidence)
        } else {
            Self::User(evidence)
        }
    }
}
