// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Locks of a virtual transaction (layers.md "Locks"). A lock is two data
//! groups in the partition of its key, changed in one native transaction:
//!
//! - `bigip_lock_<key>`, exclusive by name, with the holder and the expiry;
//! - `bigip_held_<key>_<token>`, one for each acquisition.
//!
//! A change that names a `held` group of another acquisition fails as a
//! whole, so a late holder never overwrites the one that stole the lock.
//! The forms here are pure; each codec encodes them for its driver.

use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::port::Step;

/// The longest token. A data group name has a limit, and the token is in it.
pub const MAX_TOKEN: usize = 32;

/// What a native lock transaction does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockOp<'a> {
    /// Takes a free lock.
    Acquire,
    /// Moves the expiry of a lock that this token holds.
    Renew,
    /// Takes an expired lock from the token `old`.
    Steal {
        /// The token of the acquisition that held the lock.
        old: &'a str,
    },
    /// Gives up the lock, only with the token of this acquisition.
    Release,
}

/// One change of a data group, in the partition of the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupChange {
    /// Makes a data group with these records. Fails if it exists.
    Create {
        /// The partition.
        partition: String,
        /// The name of the data group.
        name: String,
        /// The records: name and data.
        records: Vec<(String, String)>,
    },
    /// Replaces the records of a data group. Fails if it is missing.
    Records {
        /// The partition.
        partition: String,
        /// The name of the data group.
        name: String,
        /// The records: name and data.
        records: Vec<(String, String)>,
    },
    /// Changes the description of a data group, which proves that it is
    /// there. Fails if it is missing.
    Touch {
        /// The partition.
        partition: String,
        /// The name of the data group.
        name: String,
        /// The new description: one word.
        note: String,
    },
    /// Deletes a data group. Fails if it is missing.
    Delete {
        /// The partition.
        partition: String,
        /// The name of the data group.
        name: String,
    },
}

pub(crate) fn digest(key: &ObjectRef) -> String {
    hex::encode(Sha256::digest(key.to_string()))[..12].to_owned()
}

/// The partition of a key: the first folder of its name.
#[must_use]
pub fn partition(key: &ObjectRef) -> String {
    first_folder(key).to_owned()
}

/// The first folder of the name of a key. An object in no folder, such as a
/// database variable, belongs to `Common`.
pub(crate) fn first_folder(key: &ObjectRef) -> &str {
    key.name
        .as_deref()
        .and_then(|name| name.strip_prefix('/'))
        .and_then(|name| name.split('/').next())
        .unwrap_or("Common")
}

/// The name of the lock group of a key.
#[must_use]
pub fn lock_group(key: &ObjectRef) -> String {
    format!("bigip_lock_{}", digest(key))
}

/// The name of the `held` group of one acquisition.
#[must_use]
pub fn held_group(key: &ObjectRef, token: &str) -> String {
    format!("bigip_held_{}_{token}", digest(key))
}

/// Checks that a token can go in a data group name.
///
/// # Errors
/// `invalid`, code `bigip.lock.token`.
pub fn check_token(token: &str) -> Result<(), Problem> {
    if token.is_empty()
        || token.len() > MAX_TOKEN
        || !token.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.lock.token",
            format!("a lock token has 1 to {MAX_TOKEN} letters and digits"),
        ));
    }
    Ok(())
}

/// The changes of one native lock transaction.
///
/// # Errors
/// As [`check_token`], for each token.
pub fn changes(
    op: LockOp<'_>,
    key: &ObjectRef,
    token: &str,
    expiry: u64,
) -> Result<Vec<GroupChange>, Problem> {
    check_token(token)?;
    let partition = partition(key);
    let lock = lock_group(key);
    let held = held_group(key, token);
    let records = vec![
        ("holder".to_owned(), token.to_owned()),
        ("expiry".to_owned(), expiry.to_string()),
    ];
    let create_held = GroupChange::Create {
        partition: partition.clone(),
        name: held.clone(),
        records: vec![("token".to_owned(), token.to_owned())],
    };
    Ok(match op {
        LockOp::Acquire => vec![
            GroupChange::Create {
                partition: partition.clone(),
                name: lock,
                records,
            },
            create_held,
        ],
        LockOp::Renew => vec![
            GroupChange::Records {
                partition: partition.clone(),
                name: lock,
                records,
            },
            GroupChange::Touch {
                partition,
                name: held,
                note: format!("renewed-{expiry}"),
            },
        ],
        LockOp::Steal { old } => {
            check_token(old)?;
            vec![
                GroupChange::Records {
                    partition: partition.clone(),
                    name: lock,
                    records,
                },
                GroupChange::Delete {
                    partition: partition.clone(),
                    name: held_group(key, old),
                },
                create_held,
            ]
        }
        LockOp::Release => release(key, token)?,
    })
}

/// The changes that give up a lock: the `held` group first, so that the
/// change fails for a token that is gone. A switch puts them before its
/// fence.
///
/// # Errors
/// As [`check_token`].
pub fn release(key: &ObjectRef, token: &str) -> Result<Vec<GroupChange>, Problem> {
    check_token(token)?;
    let partition = partition(key);
    Ok(vec![
        GroupChange::Delete {
            partition: partition.clone(),
            name: held_group(key, token),
        },
        GroupChange::Delete {
            partition,
            name: lock_group(key),
        },
    ])
}

/// Who holds a lock, from the records of its lock group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// The token of the acquisition.
    pub token: String,
    /// Seconds since 1970 when the lock expires, by the clock of its holder.
    pub expiry: u64,
}

/// The holder in the records of a lock group. `None` for a group with other
/// records.
pub(crate) fn holder(records: &[(String, String)]) -> Option<Holder> {
    let data = |name: &str| {
        records
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, data)| data)
    };
    let token = data("holder")?;
    check_token(token).ok()?;
    Some(Holder {
        token: token.clone(),
        expiry: data("expiry")?.parse().ok()?,
    })
}

fn path(partition: &str, name: &str) -> String {
    format!("/mgmt/tm/ltm/data-group/internal/~{partition}~{name}")
}

fn records_json(records: &[(String, String)]) -> serde_json::Value {
    records
        .iter()
        .map(|(name, data)| json!({"name": name, "data": data}))
        .collect()
}

fn records_tmsh(records: &[(String, String)]) -> String {
    records
        .iter()
        .map(|(name, data)| format!("{name} {{ data {data} }}"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl GroupChange {
    /// The REST request in a REST transaction.
    #[must_use]
    pub fn rest(&self) -> Step {
        let (method, path, body) = match self {
            Self::Create {
                partition,
                name,
                records,
            } => (
                "POST",
                "/mgmt/tm/ltm/data-group/internal".to_owned(),
                json!({"name": name, "partition": partition, "type": "string",
                       "records": records_json(records)}),
            ),
            Self::Records {
                partition,
                name,
                records,
            } => (
                "PATCH",
                path(partition, name),
                json!({"records": records_json(records)}),
            ),
            Self::Touch {
                partition,
                name,
                note,
            } => ("PATCH", path(partition, name), json!({"description": note})),
            Self::Delete { partition, name } => {
                ("DELETE", path(partition, name), serde_json::Value::Null)
            }
        };
        Step::Rest {
            method: method.into(),
            path,
            body,
        }
    }

    /// The tmsh command in a `cli transaction`. Names, tokens and data are
    /// letters, digits and `_` or `-`, so nothing needs quotes.
    #[must_use]
    pub fn tmsh(&self) -> Step {
        let command = match self {
            Self::Create {
                partition,
                name,
                records,
            } => format!(
                "create ltm data-group internal /{partition}/{name} type string records add {{ {} }}",
                records_tmsh(records)
            ),
            Self::Records {
                partition,
                name,
                records,
            } => format!(
                "modify ltm data-group internal /{partition}/{name} records replace-all-with {{ {} }}",
                records_tmsh(records)
            ),
            Self::Touch {
                partition,
                name,
                note,
            } => format!("modify ltm data-group internal /{partition}/{name} description {note}"),
            Self::Delete { partition, name } => {
                format!("delete ltm data-group internal /{partition}/{name}")
            }
        };
        Step::Tmsh { command }
    }
}

/// The problem of a lock transaction that the device refused, from the
/// native message ID: a group that exists means another holder, and a
/// group that is missing means this token no longer holds the lock.
#[must_use]
pub fn refusal(op: LockOp<'_>, key: &ObjectRef, cause: Problem) -> Problem {
    let exists = cause.native.message_id.as_deref() == Some(crate::EXISTS_ID);
    let missing = cause.native.message_id.as_deref() == Some(crate::MISSING_ID);
    let (class, code, message) = match op {
        LockOp::Acquire if exists => (
            Class::Conflict,
            "bigip.lock.held",
            format!("another writer holds the lock of {key}"),
        ),
        LockOp::Steal { .. } if missing || exists => (
            Class::Conflict,
            "bigip.lock.lost",
            format!("another writer took the lock of {key} first"),
        ),
        _ if missing => (
            Class::Conflict,
            "bigip.lock.lost",
            format!("this acquisition no longer holds the lock of {key}"),
        ),
        _ => return cause,
    };
    Problem::new(class, code, message)
        .target(key.to_string())
        .caused_by(cause)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> ObjectRef {
        ObjectRef::new("ltm/virtual", "/P/vs")
    }

    #[test]
    fn a_lock_is_a_pair_in_the_partition_of_its_key() {
        let acquire = changes(LockOp::Acquire, &key(), "a1", 60).unwrap();
        let names: Vec<String> = acquire
            .iter()
            .map(|c| match c {
                GroupChange::Create {
                    partition, name, ..
                } => format!("{partition}/{name}"),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            names,
            [
                format!("P/{}", lock_group(&key())),
                format!("P/{}", held_group(&key(), "a1"))
            ]
        );
        assert_eq!(
            acquire[0].tmsh().native(),
            format!(
                "create ltm data-group internal /P/{} type string records add {{ holder {{ data a1 }} expiry {{ data 60 }} }}",
                lock_group(&key())
            )
        );
    }

    #[test]
    fn a_steal_and_a_release_name_the_held_group_of_a_token() {
        let steal = changes(LockOp::Steal { old: "a1" }, &key(), "a2", 90).unwrap();
        assert!(steal.contains(&GroupChange::Delete {
            partition: "P".into(),
            name: held_group(&key(), "a1"),
        }));
        let release = release(&key(), "a2").unwrap();
        // The held group goes first, so a token that is gone fails the
        // change before the lock goes.
        assert_eq!(
            release[0],
            GroupChange::Delete {
                partition: "P".into(),
                name: held_group(&key(), "a2"),
            }
        );
        assert_eq!(
            release[1].rest().native(),
            format!(
                "DELETE /mgmt/tm/ltm/data-group/internal/~P~{}",
                lock_group(&key())
            )
        );
    }

    #[test]
    fn a_token_is_letters_and_digits() {
        for bad in ["", "a-1", "a 1", &"x".repeat(MAX_TOKEN + 1)] {
            assert_eq!(
                changes(LockOp::Acquire, &key(), bad, 1).unwrap_err().code,
                "bigip.lock.token"
            );
        }
    }

    #[test]
    fn a_refusal_tells_a_holder_from_a_lost_lock() {
        let native = |id: &str| {
            Problem::new(Class::Conflict, "bigip.rest.status", "refused").native(
                bigip_call::Native {
                    message_id: Some(id.into()),
                    ..bigip_call::Native::default()
                },
            )
        };
        let held = refusal(LockOp::Acquire, &key(), native(crate::EXISTS_ID));
        assert_eq!(held.code, "bigip.lock.held");
        let lost = refusal(LockOp::Release, &key(), native(crate::MISSING_ID));
        assert_eq!(lost.code, "bigip.lock.lost");
        let other = refusal(LockOp::Renew, &key(), native("01070734"));
        assert_eq!(other.code, "bigip.rest.status");
    }
}
