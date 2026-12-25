// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The JSON forms of what a comparison and a deployment of AS3 show. They have
//! the names of objects and properties, and never a value.

use std::collections::BTreeMap;

use bigip_control::application::as3::{Effect, FileState, ObjectChange, Review, TemporaryFile};
use serde_json::{Value, json};

/// What the last comparison found, for each tenant.
#[must_use]
pub fn reviews(reviews: &BTreeMap<String, Review>) -> Value {
    let one = |(tenant, review): (&String, &Review)| {
        json!({
            "tenant": tenant,
            "version": review.version,
            "lock_key": review.lock_key,
            "changes": changes(&review.changes),
            "drift": changes(&review.drift),
        })
    };
    reviews.iter().map(one).collect()
}

fn changes(changes: &[ObjectChange]) -> Value {
    let one = |change: &ObjectChange| {
        let effect = match change.effect {
            Effect::Create => "create",
            Effect::Change => "change",
            Effect::Delete => "delete",
        };
        json!({
            "effect": effect,
            "kind": change.object().kind.path(),
            "path": change.path,
            "properties": change.properties,
            "only_secrets": change.is_only_secrets(),
        })
    };
    changes.iter().map(one).collect()
}

/// The temporary files of a run. A file that stays has the reason.
#[must_use]
pub fn temporary_files(files: &[TemporaryFile]) -> Value {
    let one = |file: &TemporaryFile| {
        let (state, reason) = match file.state {
            FileState::Removed => ("removed", Value::Null),
            FileState::Left(reason) => ("left", json!(reason)),
        };
        json!({"path": file.path, "state": state, "reason": reason})
    };
    files.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bigip_control::application::as3::Reason;

    #[test]
    fn a_file_that_stays_has_its_reason() {
        let file = |state| TemporaryFile {
            path: "/a".into(),
            state,
        };
        let files = [
            file(FileState::Removed),
            file(FileState::Left(Reason::OtherRequest)),
        ];
        assert_eq!(
            temporary_files(&files),
            json!([
                {"path": "/a", "state": "removed", "reason": null},
                {"path": "/a", "state": "left", "reason": "other-request"},
            ])
        );
    }

    #[test]
    fn a_change_of_only_secrets_is_marked() {
        let change = ObjectChange {
            effect: Effect::Change,
            kind: "ltm monitor https".into(),
            path: "/Shop/A1/probe".into(),
            properties: ["password".into()].into(),
        };
        let review = Review {
            version: "3.56.0-10".into(),
            lock_key: None,
            changes: vec![change],
            drift: vec![],
        };
        let value = reviews(&BTreeMap::from([("Shop".into(), review)]));
        assert_eq!(value[0]["tenant"], "Shop");
        assert_eq!(value[0]["changes"][0]["kind"], "ltm/monitor/https");
        assert_eq!(value[0]["changes"][0]["only_secrets"], true);
        assert_eq!(value[0]["drift"], json!([]));
    }
}
