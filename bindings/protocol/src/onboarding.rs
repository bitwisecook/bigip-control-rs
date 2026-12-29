// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The JSON forms of the reads of Declarative Onboarding. They have the names
//! of entries and properties. Only [`changes`] has values, and never a secret.

use bigip_control::baseline::onboarding::{
    DocumentChanges, Effect, Entry, Extension, FieldChange, Footprint, History, Preview,
    SideEffect, Task, TaskState, Unclear,
};
use bigip_object::{FieldState, ObjectRef, Value as Native};
use serde_json::{Value, json};

/// The installed extension and the schemas that it takes.
#[must_use]
pub fn extension(extension: &Extension) -> Value {
    json!({
        "version": extension.version,
        "schema_current": extension.schema_current,
        "schema_minimum": extension.schema_minimum,
    })
}

/// The result of one task.
#[must_use]
pub fn task(task: &Task) -> Value {
    let state = match task.state {
        TaskState::Running => "running",
        TaskState::Succeeded => "succeeded",
        TaskState::Failed => "failed",
        TaskState::Unknown => "unknown",
    };
    json!({
        "id": task.id.as_str(),
        "state": state,
        "result_code": task.result_code,
        "rolled_back": task.rolled_back,
        "message_id": task.message_id,
    })
}

/// What a deployment of the document would change, as far as it is known.
#[must_use]
pub fn preview(preview: &Preview) -> Value {
    let previous = match &preview.previous {
        History::Empty => json!({"state": "empty"}),
        History::Applied(footprint) => json!({"state": "applied", "entries": entries(footprint)}),
        History::Unknown => json!({"state": "unknown"}),
    };
    let observed = match &preview.observed {
        Ok(footprint) => json!({"state": "inspected", "entries": entries(footprint)}),
        Err(refusal) => {
            json!({"state": "refused", "code": refusal.code, "reasons": refusal.reasons})
        }
    };
    let effects: Vec<_> = preview.side_effects.iter().map(side_effect).collect();
    json!({
        "requested": entries(&preview.requested),
        "previous": previous,
        "observed": observed,
        "known_classes": preview.known_classes,
        "possible_restores": preview.possible_restores.as_ref().map(entries),
        "side_effects": effects,
        "side_effects_known": preview.side_effects_known,
        "unknown_variables": preview.unknown_variables,
        "wrong_variables": preview.wrong_variables,
    })
}

/// Each native field that a document sets, with the values of now and after.
#[must_use]
pub fn changes(changes: &DocumentChanges) -> Value {
    let unmapped = changes.document.unmapped.iter();
    let unmapped = unmapped.map(|one| json!({"class": one.class, "path": one.path}));
    json!({
        "fields": changes.fields.iter().map(change).collect::<Vec<_>>(),
        "unmapped": unmapped.collect::<Vec<_>>(),
    })
}

fn change(change: &FieldChange) -> Value {
    let (effect, reason) = match change.effect {
        Effect::Same => ("same", None),
        Effect::Change => ("change", None),
        Effect::Create => ("create", None),
        Effect::Extra => ("extra", None),
        Effect::Secret => ("secret", None),
        Effect::Unclear(Unclear::NoName) => ("unclear", Some("no_name")),
        Effect::Unclear(Unclear::Packed) => ("unclear", Some("packed")),
        Effect::Unclear(Unclear::NotRead) => ("unclear", Some("not_read")),
        Effect::Unclear(Unclear::NoType) => ("unclear", Some("no_type")),
        Effect::Unclear(Unclear::Form) => ("unclear", Some("form")),
        _ => ("unclear", None),
    };
    let mut json = json!({
        "paths": change.paths,
        "key": change.key.as_ref().map(key),
        "field": change.field,
        "effect": effect,
    });
    if effect == "unclear" {
        json["reason"] = reason.into();
    }
    if change.effect != Effect::Secret {
        json["now"] = change.now.as_ref().map(state).into();
        json["after"] = change.after.as_ref().map(state).into();
    }
    json
}

fn key(object: &ObjectRef) -> Value {
    json!({
        "kind": object.kind.path(),
        "name": object.name,
        "parent": object.parent.as_deref().map(key),
    })
}

/// The state of a field in the words of the C interface, with its value.
fn state(state: &FieldState) -> Value {
    match state {
        FieldState::Known { value, .. } => json!({"state": "known", "value": native(value)}),
        FieldState::ExplicitNull => json!({"state": "null"}),
        FieldState::Unset => json!({"state": "unset"}),
        FieldState::Unread(_) => json!({"state": "unread"}),
        FieldState::Opaque(text) => {
            let value = serde_json::from_str(text).unwrap_or_else(|_| Value::from(&**text));
            json!({"state": "opaque", "value": value})
        }
    }
}

/// An integer that a double cannot hold is a text.
fn native(value: &Native) -> Value {
    match value {
        Native::Flag(flag) => (*flag).into(),
        Native::Integer(number) if number.unsigned_abs() < 1 << 53 => (*number).into(),
        Native::List(items) => items.iter().map(native).collect(),
        value => value.to_string().into(),
    }
}

/// The entry of the tenant itself has the class `Tenant` and no name.
fn entries(footprint: &Footprint) -> Value {
    let entry = |(entry, properties): (&Entry, _)| {
        let (class, name) = match entry {
            Entry::Common => ("Tenant", None),
            Entry::Object { name, class } => (class.as_str(), Some(name)),
        };
        json!({"class": class, "name": name, "properties": properties})
    };
    footprint.iter().map(entry).collect()
}

fn side_effect(effect: &SideEffect) -> Value {
    let mut json = match effect {
        SideEffect::Remove { class, name } => {
            json!({"kind": "remove", "class": class, "name": name})
        }
        SideEffect::MayRemove { class, name } => {
            json!({"kind": "may-remove", "class": class, "name": name})
        }
        SideEffect::Create { class, name } => {
            json!({"kind": "create", "class": class, "name": name})
        }
        SideEffect::RemoveCommunities { count } => {
            json!({"kind": "remove-communities", "count": count})
        }
        SideEffect::CreateCommunities { count } => {
            json!({"kind": "create-communities", "count": count})
        }
        SideEffect::OtherCommunities { device, document } => {
            json!({"kind": "other-communities", "device": device, "document": document})
        }
        SideEffect::Module { module, from, to } => {
            json!({"kind": "module", "module": module, "from": from, "to": to})
        }
    };
    json["text"] = effect.to_string().into();
    json
}

#[cfg(test)]
mod tests {
    use bigip_control::baseline::onboarding::{InspectionFailure, TaskId};

    use super::*;

    fn footprint() -> Footprint {
        let vlan = Entry::Object {
            name: "internal".into(),
            class: "VLAN".into(),
        };
        [
            (Entry::Common, ["hostname".into()].into()),
            (vlan, ["tag".into()].into()),
        ]
        .into()
    }

    fn sample(previous: History) -> Preview {
        Preview {
            requested: footprint(),
            previous,
            observed: Ok(footprint()),
            known_classes: ["VLAN".into()].into(),
            possible_restores: None,
            side_effects: vec![],
            side_effects_known: false,
            unknown_variables: ["no.such".into()].into(),
            wrong_variables: [(
                "lab.color".into(),
                "the device permits one of blue, green".into(),
            )]
            .into(),
        }
    }

    #[test]
    fn a_preview_tells_an_empty_history_from_an_unknown_one() {
        let json = preview(&sample(History::Unknown));
        assert_eq!(json["previous"], json!({"state": "unknown"}));
        assert_eq!(json["possible_restores"], Value::Null);
        assert_eq!(
            json["requested"],
            json!([
                {"class": "Tenant", "name": null, "properties": ["hostname"]},
                {"class": "VLAN", "name": "internal", "properties": ["tag"]},
            ])
        );
        assert_eq!(json["observed"]["entries"], json["requested"]);
        assert_eq!(json["unknown_variables"], json!(["no.such"]));
        let wrong = json!({"lab.color": "the device permits one of blue, green"});
        assert_eq!(json["wrong_variables"], wrong);

        let mut empty = sample(History::Empty);
        empty.possible_restores = Some(Footprint::new());
        empty.observed = Err(InspectionFailure {
            code: 412,
            reasons: vec!["a".into()],
        });
        let json = preview(&empty);
        assert_eq!(json["previous"], json!({"state": "empty"}));
        assert_eq!(json["possible_restores"], json!([]));
        assert_eq!(
            json["observed"],
            json!({"state": "refused", "code": 412, "reasons": ["a"]})
        );
        let applied = preview(&sample(History::Applied(footprint())));
        assert_eq!(applied["previous"]["state"], "applied");
        assert_eq!(applied["previous"]["entries"], json["requested"]);
    }

    #[test]
    fn each_side_effect_has_its_facts_and_a_sentence() {
        let (class, name) = (|| "VLAN".to_owned(), || "old".to_owned());
        let effects = [
            SideEffect::Remove {
                class: class(),
                name: name(),
            },
            SideEffect::MayRemove {
                class: class(),
                name: name(),
            },
            SideEffect::Create {
                class: class(),
                name: name(),
            },
            SideEffect::RemoveCommunities { count: 1 },
            SideEffect::CreateCommunities { count: 2 },
            SideEffect::OtherCommunities {
                device: 3,
                document: 1,
            },
            SideEffect::Module {
                module: "pem".into(),
                from: "nominal".into(),
                to: "none".into(),
            },
        ];
        let all: Vec<_> = effects.iter().map(side_effect).collect();
        assert_eq!(
            all[0],
            json!({"kind": "remove", "class": "VLAN", "name": "old", "text": "remove VLAN /Common/old"})
        );
        let kinds: Vec<_> = all
            .iter()
            .map(|one| one["kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "remove",
                "may-remove",
                "create",
                "remove-communities",
                "create-communities",
                "other-communities",
                "module"
            ]
        );
        assert_eq!(all[5]["device"], 3);
        assert_eq!(all[6]["to"], "none");
    }

    #[test]
    fn a_task_keeps_a_missing_code_as_null() {
        let id = "d7b29a78-374f-4d15-ae25-90e23bfc312c";
        let unknown = Task {
            id: TaskId::parse(id).unwrap(),
            state: TaskState::Unknown,
            result_code: None,
            rolled_back: false,
            message_id: None,
        };
        assert_eq!(
            task(&unknown),
            json!({"id": id, "state": "unknown", "result_code": null, "rolled_back": false, "message_id": null})
        );
    }
}
