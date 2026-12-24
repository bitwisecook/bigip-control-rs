// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! tmsh scripts. tmsh writes the options of a script after its code. In a
//! REST transaction, BIG-IP refuses a PATCH that has the code, and a PATCH
//! without the code erases it. Thus a change of a script is a delete and a
//! create in one transaction, which keeps every option (WB-076).

use bigip_call::{Class, Problem};
use bigip_conf_tree::tmsh::unquote;
use bigip_object::{FieldState, Input, Kind, Observation, Value, unescape};
use bigip_planner::{Change, Operation};
use serde_json::{Map, Value as Json, json};

use crate::port::Step;

/// The route of a delete and a create of one object in one transaction.
pub const REPLACE_ROUTE: &str = "route:rest-replace:1";

/// The options that tmsh writes after the code, each on one line.
const OPTIONS: [&str; 9] = [
    "app-service",
    "description",
    "ignore-verification",
    "partition",
    "script-checksum",
    "script-signature",
    "signing-key",
    "total-signing-status",
    "verification-status",
];

/// A create with one of these has no lab evidence. A checksum and a signature
/// are also for the code from before the change.
const NOT_GIVEN_BACK: [&str; 4] = [
    "app-service",
    "script-checksum",
    "script-signature",
    "signing-key",
];

pub(crate) fn is_script(kind: &Kind) -> bool {
    kind.path() == "cli/script"
}

/// Moves the options after the code of a script out of the code.
pub(crate) fn from_tmsh(input: &mut Input) {
    if !is_script(&input.kind) {
        return;
    }
    let Some(code) = input.code.take() else {
        return;
    };
    let mut code = &*code;
    loop {
        let (before, line) = code.rsplit_once('\n').unwrap_or(("", code));
        let option = line
            .trim_start()
            .split_once(' ')
            .filter(|(word, value)| OPTIONS.contains(word) && !value.contains('{'));
        let Some((word, value)) = option else {
            break;
        };
        if word != "partition" {
            let value = unescape(unquote(value));
            input.words.insert(word.into(), value.into());
        }
        code = before.trim_end();
    }
    input.code = Some(code.into());
}

/// The delete and the create of a change of a script. `body` is its identity,
/// and gets every value that the script has now, with the changes in place.
pub(crate) fn steps(
    object: &Observation,
    fields: &[&&Operation],
    mut body: Map<String, Json>,
    path: &str,
) -> Result<[Step; 2], Problem> {
    let key = &object.key;
    let known = crate::schema().get(&key.kind);
    let changed = |name: &str| fields.iter().any(|op| op.field.as_deref() == Some(name));
    for (name, state) in &object.fields {
        let set_by_device =
            known.is_some_and(|known| known.get(name).is_some_and(|field| field.device));
        let kept = NOT_GIVEN_BACK.contains(&&**name);
        if changed(name) || (set_by_device && !kept) {
            continue;
        }
        match state {
            FieldState::Unset => {}
            FieldState::Known {
                value: Value::Text(text),
                ..
            } if kept && matches!(&**text, "" | "none") => {}
            FieldState::Opaque(text) if &**text == "none" => {}
            FieldState::Known { value, .. }
                if !kept
                    && (&**name == crate::CODE || known.is_some_and(|k| k.get(name).is_some())) =>
            {
                let change = Change::Set(value.clone());
                let (word, value) = super::rest::rest_field(&key.kind, key, name, &change)?;
                body.insert(word, value);
            }
            _ => {
                return Err(super::rest::unsupported(
                    key,
                    format!(
                        "a change of a script makes it again, and {name} has a value that a create cannot give back"
                    ),
                ));
            }
        }
    }
    for op in fields {
        let name = op.field.as_deref().unwrap_or_default();
        let (word, value) = super::rest::rest_field(&key.kind, key, name, &op.change)?;
        body.insert(word, value);
    }
    let word = known.and_then(|known| known.code.as_deref());
    if word.is_none_or(|word| body.get(word).and_then(Json::as_str).is_none()) {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.units.baseline",
            format!("the code of {key} was not read, and a change of a script needs it"),
        )
        .target(key.to_string()));
    }
    Ok([
        Step::Rest {
            method: "DELETE".into(),
            path: path.into(),
            body: Json::Null,
        },
        Step::Rest {
            method: "POST".into(),
            path: format!("/mgmt/tm/{}", key.kind.path()),
            body: json!(body),
        },
    ])
}
