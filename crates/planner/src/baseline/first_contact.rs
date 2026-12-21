// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! First-contact password changes. A secret value lives only in the driver.

use bigip_call::{Class, Problem, secret::SecretToken};
use bigip_object::{ObjectRef, Value};

use crate::{Change, Edit, FieldPath, Operation, Plan, blocker};

/// The journal kind for a bootstrap credential.
pub const KIND: &str = "sys/first-contact";
/// The one-send bootstrap credential route.
pub const ROUTE: &str = "route:rest-first-contact:1";
const CURRENT: &str = "current-password";
const REPLACEMENT: &str = "replacement-password";
const ORIGIN: &str = "origin";

/// A bootstrap change must be bound to one account and two immutable references.
/// # Errors
/// Invalid account name or missing or identical credential versions.
pub fn password(
    account: &str,
    origin: String,
    current: SecretToken,
    replacement: SecretToken,
) -> Result<[Edit; 3], Problem> {
    if !valid_account(account)
        || current.version().is_none()
        || replacement.version().is_none()
        || current == replacement
    {
        return Err(invalid());
    }
    let key = ObjectRef::new(KIND, &format!("/{account}"));
    let secret = |field, token| Edit::Secret {
        key: key.clone(),
        path: FieldPath::new([field]),
        token,
        recorded: None,
    };
    Ok([
        Edit::Set {
            key: key.clone(),
            path: FieldPath::new([ORIGIN]),
            value: Value::Text(origin.into()),
        },
        secret(CURRENT, current),
        secret(REPLACEMENT, replacement),
    ])
}

fn valid_account(account: &str) -> bool {
    !matches!(account, "" | "." | "..")
        && account
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn account(target: &ObjectRef) -> Option<&str> {
    (target.kind.path() == KIND && target.parent.is_none()).then_some(())?;
    target
        .name
        .as_deref()?
        .strip_prefix('/')
        .filter(|name| valid_account(name))
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "first contact needs one management account and two distinct versioned password references",
    )
}

/// The verified shape of a first-contact unit.
#[derive(Debug)]
pub struct Password<'a> {
    /// The management login it changes.
    pub account: &'a str,
    /// The binding to the management origin.
    pub origin: &'a str,
    /// The current credential reference.
    pub current: &'a SecretToken,
    /// The replacement credential reference.
    pub replacement: &'a SecretToken,
}

impl<'a> Password<'a> {
    /// Decodes the exact semantic operations of this route.
    /// # Errors
    /// The operations do not represent one isolated password change.
    pub fn from_operations(ops: &'a [Operation]) -> Result<Self, Problem> {
        let [binding, old, new] = ops else {
            return Err(invalid());
        };
        let account = account(&binding.target).ok_or_else(invalid)?;
        let (
            Change::Set(Value::Text(origin)),
            Change::Secret(current),
            Change::Secret(replacement),
        ) = (&binding.change, &old.change, &new.change)
        else {
            return Err(invalid());
        };
        if binding.field.as_deref() != Some(ORIGIN)
            || old.field.as_deref() != Some(CURRENT)
            || new.field.as_deref() != Some(REPLACEMENT)
            || old.target != binding.target
            || new.target != binding.target
            || current.version().is_none()
            || replacement.version().is_none()
            || current == replacement
            || origin.is_empty()
            || ops.iter().any(|op| op.inverse != Change::Irreversible)
        {
            return Err(invalid());
        }
        Ok(Self {
            account,
            origin,
            current,
            replacement,
        })
    }
}

pub(crate) fn plan(edits: &[Edit]) -> Plan {
    let target = edits[0].key();
    let operations = edits
        .iter()
        .filter_map(|edit| {
            let (key, path, change) = match edit {
                Edit::Set { key, path, value } => (key, path, Change::Set(value.clone())),
                Edit::Secret {
                    key, path, token, ..
                } => (key, path, Change::Secret(token.clone())),
                _ => return None,
            };
            let [field] = path.0.as_slice() else {
                return None;
            };
            Some(Operation {
                target: key.clone(),
                field: Some(field.clone()),
                change,
                inverse: Change::Irreversible,
            })
        })
        .collect::<Vec<_>>();
    if operations.len() != edits.len() || Password::from_operations(&operations).is_err() {
        return Plan {
            blockers: vec![invalid()],
            ..Plan::default()
        };
    }
    Plan {
        operations,
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            "replaces the expired management credential and may interrupt existing logins; rollback needs separate authorisation".into(),
            target,
        )],
        ..Plan::default()
    }
}
