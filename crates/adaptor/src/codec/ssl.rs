// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The certificate entries of a client SSL profile, `cert-key-chain`. A new
//! profile shows the entry of its parent. The first entry of its own takes that
//! place, and the device has no way back (WB-078). A write of the certificate
//! of the profile does the same.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{Field, Form, Input, Kind, KindSchema, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Change, Edit, Operation, Plan};

const PROFILE: &str = "ltm/profile/client-ssl";
const SERVER: &str = "ltm/profile/server-ssl";
const ENTRY: &str = "ltm/profile/client-ssl/cert-key-chain";
pub(crate) const ENTRIES: &str = "cert-key-chain";
/// The property of REST that has the entries.
pub(crate) const PROPERTY: &str = "certKeyChain";
const INHERITS: &str = "inherit-certkeychain";
/// The fields of a profile that show its RSA entry, and change it.
const SAME: [&str; 4] = ["cert", "chain", "key", "passphrase"];
const INHERITS_CA: &str = "inherit-ca-certkeychain";
/// The fields that end the inheritance of the CA, also with the value `none`.
const CA: [&str; 6] = [
    "proxy-ca-cert",
    "proxy-ca-key",
    "proxy-ca-passphrase",
    "proxyCaCert",
    "proxyCaKey",
    "proxyCaPassphrase",
];

pub(crate) fn kind() -> KindSchema {
    let file = |kind: &str| Form::Link(vec![Kind::new(kind)]);
    KindSchema::new(ENTRY)
        .field(Field::new("cert", file("sys/file/ssl-cert")))
        .field(Field::new("key", file("sys/file/ssl-key")))
        .field(
            Field::new("chain", file("sys/file/ssl-cert"))
                .keywords(&["none"])
                .omitted("none"),
        )
        .field(Field::new("passphrase", Form::Text))
        .field(Field::new("usage", Form::Text).omitted("SERVER").fixed())
}

pub(crate) fn is_entry(kind: &Kind) -> bool {
    kind.path() == ENTRY
}

/// REST returns client SSL options as text but takes a JSON array on write.
pub(crate) fn rest_options(kind: &Kind, name: &str, change: &Change) -> Option<serde_json::Value> {
    if kind.path() != PROFILE || name != "options" {
        return None;
    }
    let Change::Set(Value::Text(text)) = change else {
        return None;
    };
    let text = text.trim();
    let options = text
        .strip_prefix('{')
        .and_then(|words| words.strip_suffix('}'))
        .unwrap_or(text);
    let words: Vec<_> = options.split_ascii_whitespace().collect();
    if words.is_empty()
        || words == ["none"]
        || !words.iter().all(|word| {
            word.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.'))
        })
    {
        return None;
    }
    Some(serde_json::json!(words))
}

/// Whether the object has a key, and a passphrase for a key that is encrypted.
pub(crate) fn has_key(kind: &Kind) -> bool {
    is_entry(kind) || matches!(kind.path().as_str(), PROFILE | SERVER)
}

/// Leaves out the entries that a profile has from its parent, and the text of
/// the entries that were read. tmsh can show a file without its folder.
pub(crate) fn settle(input: &mut Input, folder: &str) {
    if input.kind.path() != PROFILE {
        return;
    }
    if input.words.get(INHERITS).is_some_and(|w| &**w == "true") {
        input.parts.retain(|part| !is_entry(&part.kind));
    } else if !input.parts.iter().any(|part| is_entry(&part.kind)) {
        return;
    }
    input.lists.remove(ENTRIES);
    input.lists.remove(PROPERTY);
    let mut entries: Vec<_> = input
        .parts
        .iter_mut()
        .filter(|part| is_entry(&part.kind))
        .collect();
    // The reader of REST has the owner of an entry also under this name.
    for entry in &mut entries {
        entry.lists.remove("appService");
    }
    for (name, file) in entries.into_iter().flat_map(|part| &mut part.words) {
        if matches!(&**name, "cert" | "chain" | "key")
            && !file.starts_with('/')
            && &**file != "none"
        {
            let folder = match folder.trim_end_matches('/') {
                "" if !file.contains('/') => "/Common",
                folder => folder,
            };
            *file = format!("{folder}/{file}").into();
        }
    }
}

/// Whether the profile has only the entry of its parent.
pub(crate) fn inherits(object: &Observation) -> bool {
    is_on(object, INHERITS)
}

/// Whether the profile has this mark of the device.
fn is_on(profile: &Observation, mark: &str) -> bool {
    profile.key.kind.path() == PROFILE
        && profile.presence == Presence::Present
        && matches!(profile.field(mark).value(), Some(Value::Text(text)) if &**text == "true")
}

/// Whether a write of the field ends what the profile has from its parent. The
/// mark is read-only, so the older values in a revert do not bring it back.
fn ends_inheritance(profile: &Observation, field: &str) -> bool {
    SAME.contains(&field) && is_on(profile, INHERITS)
        || CA.contains(&field) && is_on(profile, INHERITS_CA)
}

/// Whether an entry gets this value also without it. No lab run sent it.
pub(crate) fn needless(kind: &Kind, field: &str, value: &Value) -> bool {
    is_entry(kind)
        && crate::schema()
            .get(kind)
            .and_then(|kind| kind.get(field)?.omitted.as_deref())
            .is_some_and(|omitted| value.to_string() == omitted)
}

/// The rules of the device for the entries, on top of those of the planner.
pub(crate) fn check(edits: &[Edit], baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    refuse_twice(edits, plan);
    refuse_last(baselines, plan);
    for op in &mut plan.operations {
        let owner = op.target.parent.as_deref().unwrap_or(&op.target);
        let Some(before) = baselines.get(owner) else {
            continue;
        };
        if is_entry(&op.target.kind) && inherits(before) && matches!(op.change, Change::Create(_)) {
            op.inverse = Change::Irreversible;
            plan.irreversible.push(
                Problem::new(
                    Class::Unsupported,
                    "bigip.preview.irreversible",
                    format!("{} cannot be undone: {owner} has the certificates of its parent, and BIG-IP does not give them back after the first own entry", op.target),
                )
                .target(op.target.to_string()),
            );
        }
        if let Some(field) = &op.field
            && op.target.kind.path() == PROFILE
            && ends_inheritance(before, field)
        {
            op.inverse = Change::Irreversible;
            plan.irreversible.push(
                Problem::new(
                    Class::Unsupported,
                    "bigip.preview.irreversible",
                    format!("the change of {owner} {field} cannot be undone: the profile has the certificates of its parent, and BIG-IP does not give them back after the first own value"),
                )
                .target(op.target.to_string()),
            );
        }
        if op.target.kind.path() == PROFILE
            && op.change == Change::Delete
            && is_on(before, INHERITS_CA)
            && let Change::Create(fields) = &mut op.inverse
        {
            fields.retain(|name, _| !CA.contains(&&**name));
        }
        // The entries, or the parent, give these fields again.
        let own = before.parts.values().any(|part| is_entry(&part.key.kind));
        if op.target.kind.path() == PROFILE
            && op.change == Change::Delete
            && (own || inherits(before))
            && let Change::Create(fields) = &mut op.inverse
        {
            fields.retain(|name, _| !SAME.contains(&&**name));
        }
    }
}

/// One warning for each server SSL profile whose change leaves it with
/// `untrusted-cert-response-control ignore` and a required certificate. The lab
/// saw that BIG-IP then does not check the name of the server either.
pub(crate) fn unchecked_names(
    operations: &[Operation],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Problem> {
    const UNTRUSTED: &str = "untrusted-cert-response-control";
    const MODE: &str = "peer-cert-mode";
    const NAME: &str = "authenticate-name";
    let given = |op: &Operation, name: &str| match (&op.change, op.field.as_deref()) {
        (Change::Create(fields), _) => fields.get(name).map(Value::to_string),
        (Change::Set(value), Some(field)) if field == name => Some(value.to_string()),
        _ => None,
    };
    let of_servers = || {
        operations
            .iter()
            .filter(|op| op.target.kind.path() == SERVER)
    };
    let changed: BTreeSet<&ObjectRef> = of_servers()
        .filter(|op| {
            [UNTRUSTED, MODE, NAME]
                .iter()
                .any(|name| given(op, name).is_some())
        })
        .map(|op| &op.target)
        .collect();
    let after = |key: &ObjectRef, name: &str| {
        of_servers()
            .filter(|op| op.target == *key)
            .filter_map(|op| given(op, name))
            .next_back()
            .or_else(|| Some(baselines.get(key)?.fields.get(name)?.value()?.to_string()))
    };
    changed
        .into_iter()
        .filter(|key| after(key, UNTRUSTED).as_deref() == Some("ignore"))
        // A new profile can have the mode from its parent.
        .filter(|key| after(key, MODE).as_deref() != Some("ignore"))
        .map(|key| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.unchecked-name",
                format!(
                    "{key} accepts a server with an untrusted certificate, and then BIG-IP does \
                     not check {NAME} either: set {UNTRUSTED} to drop to keep both checks"
                ),
            )
            .target(key.to_string())
        })
        .collect()
}

/// Sends the recorded token of an entry again when REST writes the list of the
/// entries: BIG-IP erases a passphrase that the list does not have.
pub(crate) fn repeat_tokens(edits: &[Edit], plan: &mut Plan) {
    for edit in edits {
        let Edit::Secret {
            key,
            path,
            token,
            recorded: Some(recorded),
        } = edit
        else {
            continue;
        };
        let (entry, field) = match &path.0[..] {
            [field] if is_entry(&key.kind) => (key.clone(), field),
            [parts, name, field] if **parts == *ENTRIES => {
                (key.clone().part(Kind::new(ENTRY), name), field)
            }
            _ => continue,
        };
        let is_other =
            |op: &Operation| op.target.parent == entry.parent && is_entry(&op.target.kind);
        let is_done = |op: &Operation| {
            op.target == entry && (op.change == Change::Delete || op.field.as_ref() == Some(field))
        };
        if token == recorded
            && plan.operations.iter().any(is_other)
            && !plan.operations.iter().any(is_done)
        {
            plan.operations.push(Operation {
                target: entry,
                field: Some(field.clone()),
                change: Change::Secret(token.clone()),
                inverse: Change::Secret(token.clone()),
            });
        }
    }
}

/// Refuses a plan that manages the RSA entry of a profile by its name and also
/// through the fields of the profile.
fn refuse_twice(edits: &[Edit], plan: &mut Plan) {
    let mut fields: BTreeMap<&ObjectRef, &str> = BTreeMap::new();
    let mut entries: BTreeSet<&ObjectRef> = BTreeSet::new();
    for edit in edits.iter().filter(|edit| !edit.is_requirement()) {
        let key = edit.key();
        if is_entry(&key.kind) {
            entries.extend(key.parent.as_deref());
        }
        if key.kind.path() != PROFILE {
            continue;
        }
        let names: Vec<&str> = match edit {
            Edit::Set { path, .. }
            | Edit::Pending { path, .. }
            | Edit::Clear { path, .. }
            | Edit::Secret { path, .. } => path.0.first().map(AsRef::as_ref).into_iter().collect(),
            Edit::Add { fields, .. }
            | Edit::Restore { fields, .. }
            | Edit::Ensure { fields, .. } => fields.keys().map(AsRef::as_ref).collect(),
            Edit::Converge { managed, .. } => managed.iter().map(AsRef::as_ref).collect(),
            _ => vec![],
        };
        for name in names {
            if name == ENTRIES {
                entries.insert(key);
            } else if SAME.contains(&name) {
                fields.insert(key, name);
            }
        }
    }
    for (key, name) in fields {
        if entries.contains(key) {
            plan.blockers.push(
                Problem::new(
                    Class::Invalid,
                    "bigip.preview.path",
                    format!("{key} has {name} and {ENTRIES}, and {name} is a value of the RSA entry: give only {ENTRIES}"),
                )
                .target(key.to_string()),
            );
        }
    }
}

/// Refuses the removal of the last entry of a profile that stays.
fn refuse_last(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    let of = |op: &bigip_planner::Operation| {
        let owner = op
            .target
            .parent
            .as_deref()
            .filter(|_| is_entry(&op.target.kind));
        owner.cloned()
    };
    let gone = |key: &ObjectRef| {
        let mut ops = plan.operations.iter();
        ops.any(|op| op.target == *key && op.change == Change::Delete)
    };
    let owners: BTreeSet<ObjectRef> = plan
        .operations
        .iter()
        .filter(|op| op.change == Change::Delete)
        .filter_map(of)
        .collect();
    let empty = |owner: &ObjectRef| {
        let added = |op: &bigip_planner::Operation| {
            matches!(op.change, Change::Create(_)) && of(op).as_ref() == Some(owner)
        };
        let mut before = baselines
            .get(owner)
            .into_iter()
            .flat_map(|o| o.parts.values());
        !gone(owner)
            && !before.any(|part| is_entry(&part.key.kind) && !gone(&part.key))
            && !plan.operations.iter().any(added)
    };
    let refused: Vec<_> = owners
        .iter()
        .filter(|owner| empty(owner))
        .map(|owner| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                format!(
                    "{owner} must keep an entry in {ENTRIES}: add the new one in the same change"
                ),
            )
            .target(owner.to_string())
        })
        .collect();
    plan.blockers.extend(refused);
}

#[cfg(test)]
#[test]
fn the_client_ssl_option_list_uses_an_array_when_written_by_rest() {
    let kind = Kind::new(PROFILE);
    let profile = ObjectRef::new(PROFILE, "/P/web");
    let value = Change::Set("{ no-tlsv1.1 no-tlsv1 }".into());
    let (property, body) = super::rest::rest_field(&kind, &profile, "options", &value).unwrap();
    assert_eq!(property, "tmOptions");
    assert_eq!(body, serde_json::json!(["no-tlsv1.1", "no-tlsv1"]));
    let clear = Change::Set("none".into());
    let (_, body) = super::rest::rest_field(&kind, &profile, "options", &clear).unwrap();
    assert_eq!(body, serde_json::json!("none"));
}
