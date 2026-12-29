// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a field, or the reason that there is none.
//!
//! A field that is not set gives `None`. A field that the source cannot give is
//! an error that names the object, the field and the source, so no program takes
//! it for a field that is not set. Every binding gives the same errors.

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Observation, UnreadReason, Value};

use crate::codec::declared;

/// The code of a field that the load did not read.
pub const NOT_LOADED: &str = "bigip.view.not-loaded";
/// The code of a field that this source never gives, or that it leaves out at a
/// default that no public document gives.
pub const NOT_PROVIDED: &str = "bigip.view.not-provided";
/// The code of a field that the source has and could not read, such as the
/// public key of a key that has a passphrase.
pub const NOT_READABLE: &str = "bigip.view.not-readable";
/// The code of a field that the account cannot see.
pub const NOT_VISIBLE: &str = "bigip.view.not-visible";

/// The value of a field. `None` is a field that is not set.
///
/// # Errors
/// [`NOT_PROVIDED`], [`NOT_READABLE`], [`NOT_VISIBLE`] or [`NOT_LOADED`], with
/// the object as the target and the source of the object.
pub fn value<'v>(object: &'v Observation, field: &str) -> Result<Option<&'v Value>, Problem> {
    let source = &object.provenance.source;
    let declared = **source == *declared::SOURCE;
    let load = "load it with device.load or device.extend";
    let (class, code, why) = match object.fields.get(field) {
        Some(FieldState::Known { value, .. }) => return Ok(Some(value)),
        Some(FieldState::ExplicitNull | FieldState::Unset) => return Ok(None),
        _ if object.blocks.contains_key(field) => (
            Class::Invalid,
            NOT_READABLE,
            "it is a nested block and has no value of its own: read its entries from the blocks of the object".to_owned(),
        ),
        Some(FieldState::Opaque(_)) if declared => (
            Class::Invalid,
            NOT_READABLE,
            "the document gives a secret, a short name or a value of another form".to_owned(),
        ),
        Some(FieldState::Opaque(_)) => (
            Class::Invalid,
            NOT_LOADED,
            format!("its value is opaque; {load}"),
        ),
        Some(FieldState::Unread(UnreadReason::Unsupported)) | None if declared => (
            Class::Unsupported,
            NOT_PROVIDED,
            "the document does not give it".to_owned(),
        ),
        Some(FieldState::Unread(UnreadReason::Unsupported)) => (
            Class::Unsupported,
            NOT_PROVIDED,
            format!("the {source} driver does not give it"),
        ),
        Some(FieldState::Unread(UnreadReason::Failed(reason))) => {
            (Class::Unsupported, NOT_READABLE, reason.to_string())
        }
        Some(FieldState::Unread(UnreadReason::NotVisible)) => (
            Class::Denied,
            NOT_VISIBLE,
            "the account cannot see it".to_owned(),
        ),
        None if crate::codec::is_unstated(&object.key.kind, field) => (
            Class::Unsupported,
            NOT_PROVIDED,
            format!("the {source} source leaves it out at its default, which is not known here"),
        ),
        Some(FieldState::Unread(UnreadReason::NotRequested | UnreadReason::Truncated)) | None => (
            Class::Invalid,
            NOT_LOADED,
            format!("the load did not read it; {load}"),
        ),
    };
    let mut problem = Problem::new(class, code, format!("{} {field}: {why}", object.key));
    problem.native.source = Some((&**source).into());
    Err(problem.target(object.key.to_string()))
}

#[cfg(test)]
mod tests {
    use bigip_object::ObjectRef;
    use bigip_planner::{Edit, FieldPath, plan_with};

    use super::*;
    use crate::codec::tmsh::read_text;

    /// The disk monitors of SNMP are a list of blocks.
    #[test]
    fn a_nested_block_says_where_its_entries_are() {
        let key = ObjectRef::new("sys/snmp", "");
        let text = "sys snmp {\n    disk-monitors {\n        root {\n            path /\n        }\n    }\n}\n";
        let plan = crate::ReadPlan {
            kinds: [key.kind.clone()].into(),
            ..crate::ReadPlan::default()
        };
        let batch = read_text(text, "/Common", &plan, "tmsh");
        let view = crate::assemble("east", batch, &crate::Read::kind("sys/snmp")).unwrap();
        let object = view.observation(&key).unwrap();
        let problem = value(object, "disk-monitors").unwrap_err();
        assert_eq!(problem.code, NOT_READABLE);
        assert!(problem.message.contains("nested block"), "{problem:?}");
    }

    /// `net vlan` has `fwd-mode`, and no public document gives its default.
    #[test]
    fn a_field_that_a_text_leaves_out_is_never_lost_without_a_word() {
        let key = ObjectRef::new("net/vlan", "/Common/v");
        let read = |body: &str| {
            let text = format!("net vlan /Common/v {{\n{body}    tag 5\n}}\n");
            let plan = crate::ReadPlan {
                names: vec![key.clone()],
                ..crate::ReadPlan::default()
            };
            let batch = read_text(&text, "/", &plan, "tmsh");
            let view = crate::assemble("east", batch, &crate::Read::key(key.clone())).unwrap();
            view.observation(&key).unwrap().clone()
        };
        let set = [Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["fwd-mode"]),
            value: "l2".into(),
        }];
        let preview = |object: Observation| {
            let seen = [(key.clone(), object)].into();
            plan_with(&seen, &set, Some(crate::schema()))
        };

        let left_out = read("");
        let problem = value(&left_out, "fwd-mode").unwrap_err();
        assert_eq!(&*problem.code, NOT_PROVIDED);
        assert!(problem.message.contains("leaves it out at its default"));
        let plan = preview(left_out);
        assert!(plan.operations.is_empty(), "{plan:?}");
        assert_eq!(plan.blockers.len(), 1, "{plan:?}");

        // A device gives each setting, because the driver lists `all-properties`.
        let plan = preview(read("    fwd-mode l3\n"));
        assert!(plan.blockers.is_empty(), "{plan:?}");
        assert_eq!(
            plan.operations[0].inverse,
            bigip_planner::Change::Set("l3".into())
        );
    }
}
