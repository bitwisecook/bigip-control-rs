// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The database variables of a device, `sys/db`. The device gives the range
//! and the default of each one with its value.

use bigip_call::secret::is_secret_variable;
use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Fit, Kind, ObjectRef, Observation, Value, ValueRange};

use crate::{Change, FieldEdit, Proposed, blocker};

/// The kind of a database variable.
pub const KIND: &str = "sys/db";

/// The one field that a change can write.
pub const VALUE: &str = "value";

/// The field with the default of the device.
pub const DEFAULT: &str = "default-value";
/// The field with the text of the range.
pub const RANGE: &str = "value-range";

/// The fields that decide what a change writes, so they are a part of its
/// baseline.
pub const RULES: [&str; 2] = [DEFAULT, RANGE];

/// The variables that the running system writes. On BIG-IP 21.1.0.4 their value
/// differs from the default and is in no file. F5 says in bug 1632925 that a
/// daemon writes `failover.crcvalues`.
const STATE: [&str; 6] = [
    "failover.crcvalues",
    "failover.linksup",
    "failover.state",
    "license.operational",
    "provision.tmmcountactual",
    "tmm.threadsactual",
];

/// The variables whose name says that they are a state, without a proof.
const DOUBTFUL: [&str; 4] = [
    "failover.activetime",
    "failover.somehascores",
    "failover.standbytime",
    "failover.substate",
];

fn is_one_of(key: &ObjectRef, names: &[&str]) -> bool {
    let name = key.name.as_deref().unwrap_or_default();
    is_variable(&key.kind) && names.contains(&name)
}

/// Whether a variable is possibly a state of the running system.
#[must_use]
pub fn may_be_state(key: &ObjectRef) -> bool {
    is_one_of(key, &DOUBTFUL)
}

/// Whether an object of this kind is a database variable.
#[must_use]
pub fn is_variable(kind: &Kind) -> bool {
    kind.path() == KIND
}

/// The values that the device permits. `None` when the source did not give
/// them, such as an SCF.
#[must_use]
pub fn range(variable: &Observation) -> Option<ValueRange> {
    match variable.fields.get(RANGE)?.value()? {
        Value::Text(text) => Some(ValueRange::read(text)),
        _ => None,
    }
}

/// Whether a field of an object holds a secret.
#[must_use]
pub fn is_secret(object: &Observation, field: &str) -> bool {
    let name = object.key.name.as_deref().unwrap_or_default();
    is_secret_of(&object.key.kind, name, range(object).as_ref(), field)
}

/// Whether a field of an object with this kind and name holds a secret. The
/// range is that of a variable, if the source gave it.
#[must_use]
pub fn is_secret_of(kind: &Kind, name: &str, range: Option<&ValueRange>, field: &str) -> bool {
    if !is_variable(kind) {
        return bigip_call::secret::is_secret(&kind.path(), field);
    }
    let text = range.map(|range| matches!(range, ValueRange::Text { .. } | ValueRange::Other(_)));
    matches!(field, VALUE | DEFAULT) && is_secret_variable(name, text)
}

/// The change of an edit. A reset writes the default that the device gave, so
/// the readback and the inverse are those of an ordinary value.
pub(crate) fn change(
    variable: &Observation,
    field: &str,
    edit: &FieldEdit<'_>,
) -> Result<(Proposed, Change), Problem> {
    let key = &variable.key;
    let refuse = |class, code, why: String| Err(blocker(class, code, format!("{key} {why}"), key));
    if field != VALUE {
        return refuse(
            Class::Invalid,
            "bigip.preview.variable-fixed",
            format!("{field} cannot change: a database variable has only a value to change"),
        );
    }
    if is_one_of(key, &STATE) {
        return refuse(
            Class::Invalid,
            "bigip.preview.variable-state",
            "is a state that the running system writes, and no setting".into(),
        );
    }
    match edit {
        // The caller refuses a value for a secret.
        FieldEdit::Set(value) if is_secret(variable, field) => {
            Ok((Proposed::Default, Change::Set((*value).clone())))
        }
        FieldEdit::Set(value) => match word(variable, value) {
            Ok(word) => Ok((Proposed::Value(word.clone()), Change::Set(word))),
            Err(why) => refuse(
                Class::Invalid,
                "bigip.preview.variable-value",
                format!("does not take the value: {why}"),
            ),
        },
        FieldEdit::Clear => match variable.field(DEFAULT) {
            FieldState::Known { value, .. } => Ok((Proposed::Default, Change::Set(value))),
            _ => refuse(
                Class::Unsupported,
                "bigip.preview.variable-default",
                "has no default that a reset can write".into(),
            ),
        },
        FieldEdit::Null | FieldEdit::Pending(_) => refuse(
            Class::Invalid,
            "bigip.preview.variable-value",
            "does not take null: reset it to its default instead".into(),
        ),
    }
}

/// The refusal of a create or a delete.
pub(crate) fn not_made(key: &ObjectRef) -> Problem {
    blocker(
        Class::Invalid,
        "bigip.preview.variable-fixed",
        format!("{key} is a database variable: only the device makes and removes one"),
        key,
    )
}

/// The word that a write gives for a value, or the reason that the device does
/// not permit it. The reason does not have the value.
fn word(variable: &Observation, value: &Value) -> Result<Value, String> {
    let range = range(variable).ok_or("the read gave no range to check it against")?;
    let word = match value {
        Value::Flag(on) => match range.word(*on) {
            Some(word) => word.to_owned(),
            None => return Err(format!("the device permits {range}, and not true or false")),
        },
        Value::List(_) => return Err(format!("the device permits {range}, and not a list")),
        value => value.to_string(),
    };
    match range.check(&word) {
        Fit::No(reason) => Err(reason),
        Fit::Yes | Fit::Unknown => Ok(Value::Text(range.plain(&word).into())),
    }
}

/// The refusal of a name that is not in lower case. The device finds a variable
/// only by the lower-case name that it shows.
///
/// # Errors
/// `invalid` for such a name.
pub fn check_name(key: &ObjectRef) -> Result<(), Problem> {
    let name = key.name.as_deref().unwrap_or_default();
    let shown = name.to_ascii_lowercase();
    if !is_variable(&key.kind) || (shown == name && !name.is_empty()) {
        return Ok(());
    }
    let why = if name.is_empty() {
        format!("{key} needs the name of a variable")
    } else {
        format!("{key} names no variable: the device has it in lower case, {shown}")
    };
    Err(blocker(Class::Invalid, "bigip.key.invalid", why, key))
}

/// Whether only the device can tell if it permits a value.
#[must_use]
pub fn is_unproven(variable: &Observation, value: &Value) -> bool {
    range(variable).is_some_and(|range| range.check(&value.to_string()) == Fit::Unknown)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bigip_object::Provenance;

    use super::*;
    use crate::{Edit, FieldPath, Plan, plan};

    fn variable(name: &str, range: &str, value: &str, default: &str) -> Observation {
        let provenance = Provenance {
            source: "rest".into(),
            revision: Some(1),
            complete: true,
        };
        let mut variable = Observation::present("east", ObjectRef::new(KIND, name), provenance);
        for (field, text) in [(VALUE, value), (DEFAULT, default), ("value-range", range)] {
            let state = FieldState::explicit(Value::from(text));
            variable.fields.insert(field.into(), state);
        }
        variable
    }

    fn planned(variable: Observation, edit: impl Fn(ObjectRef, FieldPath) -> Edit) -> Plan {
        let key = variable.key.clone();
        let baselines = BTreeMap::from([(key.clone(), variable)]);
        plan(&baselines, &[edit(key, FieldPath::new([VALUE]))])
    }

    fn set(value: impl Into<Value>) -> impl Fn(ObjectRef, FieldPath) -> Edit {
        let value = value.into();
        move |key, path| Edit::Set {
            key,
            path,
            value: value.clone(),
        }
    }

    fn clear(key: ObjectRef, path: FieldPath) -> Edit {
        Edit::Clear { key, path }
    }

    #[test]
    fn a_native_value_becomes_the_word_of_the_device() {
        for (range, value, word) in [
            ("disable enable", Value::Flag(true), "enable"),
            ("false true", Value::Flag(true), "true"),
            ("integer min:0 max:9", Value::Integer(7), "7"),
            ("integer min:0 max:9", Value::from("007"), "7"),
            ("blue green", Value::from("GREEN"), "green"),
        ] {
            let plan = planned(variable("lab.x", range, "old", "old"), set(value));
            assert_eq!(plan.blockers, []);
            let [op] = &plan.operations[..] else {
                panic!("{plan:?}")
            };
            assert_eq!(op.change, Change::Set(Value::from(word)));
            assert_eq!(op.inverse, Change::Set(Value::from("old")));
        }
    }

    #[test]
    fn a_wrong_value_is_refused_before_a_write() {
        for (range, value) in [
            ("integer min:0 max:9", Value::Integer(10)),
            ("integer min:0 max:9", Value::Flag(true)),
            ("blue green", Value::from("red")),
            ("string", Value::from("")),
            ("string", Value::from("one\ntwo")),
            ("string", Value::List(vec![])),
        ] {
            let plan = planned(variable("lab.x", range, "old", "old"), set(value));
            assert_eq!(plan.blockers[0].code, "bigip.preview.variable-value");
            assert_eq!(plan.operations, []);
        }
        let mut unread = variable("lab.x", "string", "old", "old");
        unread.fields.remove("value-range");
        let plan = planned(unread, set("new"));
        assert_eq!(plan.blockers[0].code, "bigip.preview.variable-value");
    }

    #[test]
    fn a_reset_writes_the_default_of_the_device() {
        let plan = planned(variable("lab.x", "string", "new", "old"), clear);
        assert_eq!(plan.operations[0].change, Change::Set(Value::from("old")));
        assert_eq!(plan.operations[0].inverse, Change::Set(Value::from("new")));
        assert_eq!(plan.differences[0].proposed, Proposed::Default);
        let plan = planned(variable("lab.x", "string", "old", "old"), clear);
        assert_eq!((plan.operations, plan.blockers), (vec![], vec![]));
    }

    #[test]
    fn a_state_of_the_system_does_not_change() {
        for edit in [
            planned(
                variable("failover.state", "active standby", "active", "standby"),
                clear,
            ),
            planned(
                variable("failover.state", "active standby", "standby", "standby"),
                set("active"),
            ),
        ] {
            assert_eq!(edit.blockers[0].code, "bigip.preview.variable-state");
            assert_eq!(edit.operations, []);
        }
        assert!(may_be_state(&ObjectRef::new(KIND, "failover.substate")));
        assert!(!may_be_state(&ObjectRef::new(KIND, "failover.network")));
    }

    #[test]
    fn only_the_value_changes() {
        let fixed = "bigip.preview.variable-fixed";
        let other = |key, _| Edit::Clear {
            key,
            path: FieldPath::new([DEFAULT]),
        };
        let one = || variable("lab.x", "string", "old", "old");
        assert_eq!(planned(one(), other).blockers[0].code, fixed);
        let delete = |key, _| Edit::Delete { key };
        assert_eq!(planned(one(), delete).blockers[0].code, fixed);
    }

    #[test]
    fn a_secret_variable_takes_only_a_token() {
        let secret = || variable("Proxy.Password", "string", "<clear>", "<clear>");
        let plan = planned(secret(), set("hunter2"));
        assert_eq!(plan.blockers[0].code, "bigip.preview.secret-value");
        assert!(!format!("{plan:?}").contains("hunter2"));
        let token = |key, path| Edit::Secret {
            key,
            path,
            token: bigip_call::secret::SecretToken::new("proxy").unwrap(),
            recorded: None,
        };
        assert_eq!(planned(secret(), token).blockers, []);
        let number = variable("password.minlen", "integer min:6 max:255", "6", "6");
        let plan = planned(number, token);
        assert_eq!(plan.blockers[0].code, "bigip.preview.secret-field");
    }
}
