// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Staged copies of access profiles. The copy holds the profile, its access
//! policy, the items and their agents, each under the name of the
//! generation. The device makes the customization groups of the copy. The
//! switch moves each virtual server from the profile to the copy.

use std::collections::{BTreeMap, BTreeSet};

use bigip_object::{FieldState, ObjectRef, Observation, Presence, Value};
use serde_json::{Value as Json, json};

use crate::copy::logical_name;
use crate::port::{Expected, Guarantee, Need, Step, Unit};

/// The route of the stage of a copy of an access profile.
pub const ACCESS_COPY_ROUTE: &str = "route:access-copy:1";

/// The collection of access profiles.
pub const PROFILES: &str = "/mgmt/tm/apm/profile/access";

/// The checksum of a customization group with no content of its own: the
/// empty document that the device makes. A copy cannot keep other content.
pub const DEFAULT_CUSTOMIZATION: &str = "SHA1:62:fd61541c1097d460e42c50904684def2794ba70d";

/// The virtual servers in the view whose profiles name `profile`.
#[must_use]
pub fn access_users(baselines: &BTreeMap<ObjectRef, Observation>, profile: &str) -> Vec<ObjectRef> {
    named(baselines)
        .filter(|(_, name)| name == profile)
        .map(|(key, _)| key.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Each virtual server in the view with each full name in its fields.
pub(super) fn named(
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> impl Iterator<Item = (&ObjectRef, String)> {
    baselines
        .iter()
        .filter(|(key, observation)| {
            key.kind.path() == "ltm/virtual"
                && key.parent.is_none()
                && observation.presence == Presence::Present
        })
        .flat_map(|(key, observation)| {
            let names = observation.fields.iter().flat_map(|(f, s)| names(f, s));
            names.map(move |name| (key, name))
        })
}

/// The full names in a field: the words of its text, or its items. tmsh
/// lists the profiles from the root folder, without the first slash, and can
/// leave `Common` out.
fn names(field: &str, state: &FieldState) -> Vec<String> {
    let full = |word: &str| match word.find('/') {
        Some(0) => word.to_owned(),
        Some(_) => format!("/{word}"),
        None if field == "profiles" => format!("/Common/{word}"),
        None => word.to_owned(),
    };
    if let FieldState::Opaque(text) = state {
        return text
            .split(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"' | ','))
            .filter(|word| !word.is_empty())
            .map(full)
            .collect();
    }
    let items = match state.value() {
        Some(Value::List(items)) => items.as_slice(),
        Some(value) => std::slice::from_ref(value),
        None => &[],
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::Text(text) => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

/// The unit that stages a copy of the access profile `source` as `copy`.
#[must_use]
pub fn access_copy_unit(source: &ObjectRef, copy: &ObjectRef) -> Unit {
    let name = copy.name.as_deref().unwrap_or_default();
    Unit {
        key: copy.clone(),
        route: ACCESS_COPY_ROUTE.into(),
        driver: None,
        guarantee: Guarantee::Atomic,
        baseline: None,
        baseline_digest: name.into(),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![Step::Rest {
            method: "POST".into(),
            path: PROFILES.into(),
            body: json!({"source": source.name.as_deref().unwrap_or_default(), "fullPath": name}),
        }],
        footprint: vec![copy.to_string()],
        expect: vec![],
        needs: vec![Need {
            kind: copy.kind.path(),
            operation: "copy".into(),
            route: ACCESS_COPY_ROUTE.into(),
        }],
        operations: vec![],
    }
}

/// The steps that move a virtual server from the access profile `from` to
/// `to`. In REST they change the subcollection of its profiles.
#[must_use]
pub fn retarget_steps(virtual_server: &ObjectRef, from: &str, to: &str, tmsh: bool) -> Vec<Step> {
    let name = virtual_server.name.as_deref().unwrap_or_default();
    if tmsh {
        return vec![Step::Tmsh {
            command: format!(
                "modify ltm virtual {name} profiles delete {{ {from} }} profiles add {{ {to} {{ context all }} }}"
            ),
        }];
    }
    let path = crate::codec::rest::object_path(virtual_server);
    vec![
        Step::Rest {
            method: "DELETE".into(),
            path: format!("{path}/profiles/{}", bigip_driver_rest::rest_name(from)),
            body: Json::Null,
        },
        Step::Rest {
            method: "POST".into(),
            path: format!("{path}/profiles"),
            body: json!({"name": to, "context": "all"}),
        },
    ]
}

/// The access profile that the steps of [`retarget_steps`] take away from a
/// virtual server. The two profiles are generations of one logical profile.
#[must_use]
pub fn replaces(steps: &[Step]) -> Option<String> {
    let (from, to) = match steps {
        [Step::Tmsh { command }] => {
            let words = bigip_conf_tree::tmsh::words(command);
            let after = |verb: &str| {
                let found = words
                    .windows(4)
                    .find(|w| w[0] == "profiles" && w[1] == verb && w[2] == "{");
                found.map(|w| w[3].clone())
            };
            (after("delete")?, after("add")?)
        }
        [
            Step::Rest {
                method: delete,
                path,
                ..
            },
            Step::Rest {
                method: post, body, ..
            },
        ] if delete == "DELETE" && post == "POST" => {
            let (_, from) = path.split_once("/profiles/")?;
            (from.replace('~', "/"), body["name"].as_str()?.to_owned())
        }
        _ => return None,
    };
    (from != to && logical_name(&from) == logical_name(&to)).then_some(from)
}

/// The new names of the objects that a copy renames, by full path.
pub type Renames = BTreeMap<String, String>;

/// A unit of the access cycle with the names of the copy: its key, the
/// targets of its operations and checks, the values that name a renamed
/// object, and its steps.
#[must_use]
pub fn renamed(mut unit: Unit, renames: &Renames) -> Unit {
    rename_key(&mut unit.key, renames);
    for op in &mut unit.operations {
        rename_key(&mut op.target, renames);
        for change in [&mut op.change, &mut op.inverse] {
            match change {
                bigip_planner::Change::Set(value) => rename_value(value, renames),
                bigip_planner::Change::Create(fields) => {
                    for value in fields.values_mut() {
                        rename_value(value, renames);
                    }
                }
                _ => {}
            }
        }
    }
    for expect in &mut unit.expect {
        rename_key(&mut expect.target, renames);
        if let Expected::Value(value) = &mut expect.expected {
            rename_value(value, renames);
        }
    }
    for step in &mut unit.steps {
        rename_step(step, renames);
    }
    for entry in &mut unit.footprint {
        *entry = rename_words(entry, renames);
    }
    unit
}

fn rename_key(key: &mut ObjectRef, renames: &Renames) {
    if let Some(new) = key.name.as_deref().and_then(|n| renames.get(n)) {
        key.name = Some(new.as_str().into());
    }
    if let Some(parent) = key.parent.as_deref_mut() {
        rename_key(parent, renames);
    }
}

fn rename_value(value: &mut Value, renames: &Renames) {
    match value {
        Value::Text(text) => {
            if let Some(new) = renames.get(&**text) {
                *text = new.as_str().into();
            }
        }
        Value::List(items) => items.iter_mut().for_each(|i| rename_value(i, renames)),
        _ => {}
    }
}

fn rename_step(step: &mut Step, renames: &Renames) {
    match step {
        Step::Rest { path, body, .. } => {
            *path = path
                .split('/')
                .map(|segment| {
                    let (name, query) = segment
                        .split_once('?')
                        .map_or((segment, None), |(n, q)| (n, Some(q)));
                    let segment = renames
                        .iter()
                        .find(|(old, _)| bigip_driver_rest::rest_name(old) == name)
                        .map_or_else(
                            || name.to_owned(),
                            |(_, new)| bigip_driver_rest::rest_name(new),
                        );
                    query.map_or_else(|| segment.clone(), |q| format!("{segment}?{q}"))
                })
                .collect::<Vec<_>>()
                .join("/");
            rename_json(body, renames);
        }
        Step::Tmsh { command } => *command = rename_words(command, renames),
        Step::TmshSecret {
            command, settings, ..
        } => {
            *command = rename_words(command, renames);
            *settings = rename_words(settings, renames);
        }
        Step::TmshMerge { .. } | Step::Shell { .. } | Step::Form { .. } => {}
    }
}

/// Renames each string that is a renamed full path, and each pair of name
/// and partition that names one.
pub fn rename_json(value: &mut Json, renames: &Renames) {
    match value {
        Json::String(text) => {
            if let Some(new) = renames.get(text.as_str()) {
                *text = new.clone();
            }
        }
        Json::Array(items) => items.iter_mut().for_each(|i| rename_json(i, renames)),
        Json::Object(map) => {
            let full = match (map.get("partition"), map.get("name")) {
                (Some(Json::String(p)), Some(Json::String(n))) => Some(format!("/{p}/{n}")),
                _ => None,
            };
            if let Some(new) = full.and_then(|f| renames.get(&f)) {
                let short = new.rsplit('/').next().unwrap_or(new);
                map.insert("name".into(), json!(short));
            }
            map.iter_mut()
                .filter(|(k, _)| k.as_str() != "name")
                .for_each(|(_, v)| rename_json(v, renames));
        }
        _ => {}
    }
}

/// Renames each word of a text that is a renamed full path.
fn rename_words(text: &str, renames: &Renames) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(renames.get(word.as_str()).unwrap_or(word));
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;

    fn renames() -> Renames {
        [("/P/ap", "/P/ap_g1"), ("/P/ent", "/P/ent_g1")]
            .into_iter()
            .map(|(a, b)| (a.into(), b.into()))
            .collect()
    }

    #[test]
    fn the_words_of_a_command_that_name_an_object_of_the_copy_change() {
        let renamed = rename_words(
            "modify apm policy policy-item /P/ent { caption x }",
            &renames(),
        );
        assert_eq!(
            renamed,
            "modify apm policy policy-item /P/ent_g1 { caption x }"
        );
        // A longer name stays.
        assert_eq!(rename_words("/P/entry", &renames()), "/P/entry");
    }

    #[test]
    fn a_rest_step_names_the_objects_of_the_copy() {
        let mut step = Step::Rest {
            method: "PATCH".into(),
            path: "/mgmt/tm/apm/policy/policy-item/~P~ent?ver=1".into(),
            body: json!({"rules": [{"nextItem": "/P/ent"}], "items": [{"name": "ent", "partition": "P"}]}),
        };
        rename_step(&mut step, &renames());
        let Step::Rest { path, body, .. } = step else {
            unreachable!()
        };
        assert_eq!(path, "/mgmt/tm/apm/policy/policy-item/~P~ent_g1?ver=1");
        assert_eq!(body["rules"][0]["nextItem"], "/P/ent_g1");
        assert_eq!(body["items"][0]["name"], "ent_g1");
    }

    #[test]
    fn a_move_to_another_generation_replaces_the_profile() {
        let server = ObjectRef::new("ltm/virtual", "/P/vs");
        let copy = crate::copy::copy_name("/P/portal", &"a".repeat(64));
        for tmsh in [false, true] {
            let replaced =
                |from: &str, to: &str| replaces(&retarget_steps(&server, from, to, tmsh));
            assert_eq!(replaced("/P/portal", &copy).as_deref(), Some("/P/portal"));
            // A revert moves it back, with the same effect.
            assert_eq!(replaced(&copy, "/P/portal"), Some(copy.clone()));
            assert_eq!(replaced("/P/http1", "/P/http2"), None);
        }
    }

    #[test]
    fn a_virtual_server_that_names_the_profile_uses_it() {
        let key = ObjectRef::new("ltm/virtual", "/P/vs");
        let provenance = bigip_object::Provenance {
            source: "rest".into(),
            revision: Some(1),
            complete: true,
        };
        let mut observation = Observation::present("a", key.clone(), provenance);
        observation.fields.insert(
            "profilesReference".into(),
            FieldState::Opaque("/Common/http\n/P/ap\nall".into()),
        );
        let baselines = BTreeMap::from([(key.clone(), observation)]);
        assert_eq!(access_users(&baselines, "/P/ap"), slice::from_ref(&key));
        assert_eq!(access_users(&baselines, "/P/a"), Vec::<ObjectRef>::new());
        // The text of tmsh, listed from the root folder.
        let text = "{\n P/ap {\n context all\n }\n portal { }\n}";
        let mut baselines = baselines;
        let fields = &mut baselines.get_mut(&key).unwrap().fields;
        *fields = [("profiles".into(), FieldState::Opaque(text.into()))].into();
        for name in ["/P/ap", "/Common/portal"] {
            assert_eq!(access_users(&baselines, name), slice::from_ref(&key));
        }
        assert_eq!(access_users(&baselines, "/P/portal"), []);
    }
}
