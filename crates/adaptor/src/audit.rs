// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The audit after a recovery. For each field of a unit it compares three
//! images: the baseline, the after-image of the plan and the current value.
//! The fence tells which attempt committed; the audit tells what the device
//! now holds.

use bigip_call::{Call, Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Presence};
use bigip_planner::{Change, Operation};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::port::{
    Evidence, Expect, Expected, Outcome, Proof, Unit, baseline_digest, expect, key_json, locate,
    next_check, shows,
};
use crate::{Read, Source};

/// Where one field of the footprint stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It shows the after-image.
    After,
    /// It shows the baseline.
    Baseline,
    /// It shows neither.
    Other,
}

impl Standing {
    const fn as_str(self) -> &'static str {
        match self {
            Self::After => "after",
            Self::Baseline => "baseline",
            Self::Other => "other",
        }
    }
}

/// The three images of one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldAudit {
    /// The object or part, with the field.
    pub path: String,
    /// The baseline, as text. A secret shows as `sealed`.
    pub baseline: String,
    /// The after-image of the plan, as text.
    pub after: String,
    /// The current value, as text.
    pub current: String,
    /// Where the field stands.
    pub standing: Standing,
}

/// The verdict of an audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// This attempt committed, and each field shows the after-image.
    Committed,
    /// The engine attributed a successful task, with partial native readback.
    Incomplete,
    /// This attempt committed, and a later write changed some fields.
    Drifted,
    /// This attempt committed, but a field does not show the after-image at
    /// the generation of the fence. The run stops.
    Integrity,
    /// Nothing took effect, with proof.
    NotCommitted,
    /// Nothing of this run took effect, but the device shows the
    /// after-image.
    Satisfied,
    /// No fence on this path: the readback alone shows the after-image.
    ReadbackOnly,
    /// No fence on this path, and the readback does not show the
    /// after-image.
    InDoubt,
}

impl Verdict {
    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Incomplete => "incomplete",
            Self::Drifted => "drifted",
            Self::Integrity => "integrity",
            Self::NotCommitted => "not-committed",
            Self::Satisfied => "satisfied",
            Self::ReadbackOnly => "readback-only",
            Self::InDoubt => "in-doubt",
        }
    }
}

/// The record of an audit, which the journal keeps as evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audit {
    /// The conflict key of the unit.
    pub key: ObjectRef,
    /// The attempt.
    pub attempt: String,
    /// The verdict.
    pub verdict: Verdict,
    /// The source of the read.
    pub source: String,
    /// The revision of the object in the read.
    pub revision: Option<u64>,
    /// The generation of the fence, where the path gives one.
    pub fence_generation: Option<u64>,
    /// The three images of each field.
    pub fields: Vec<FieldAudit>,
}

impl Audit {
    /// The stored form.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({
            "key": key_json(&self.key),
            "attempt": self.attempt,
            "verdict": self.verdict.as_str(),
            "source": self.source,
            "revision": self.revision,
            "fence_generation": self.fence_generation,
            "fields": self.fields.iter().map(|f| json!({
                "path": f.path, "baseline": f.baseline, "after": f.after,
                "current": f.current, "standing": f.standing.as_str(),
            })).collect::<Vec<_>>(),
        })
    }
}

/// What the evidence of the path says about the attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// The fence names this attempt, or an earlier attempt of the same run.
    Fenced {
        /// The attempt that the fence names.
        winner: String,
        /// The generation of the fence, where the path gives one.
        generation: Option<u64>,
    },
    /// The path has no fence.
    Unfenced,
    /// Nothing took effect.
    NotCommitted(Proof, Problem),
}

/// Reads the key of the unit again, compares the three images of each
/// field, and gives the outcome with the audit.
#[must_use]
pub fn audit(
    source: &dyn Source,
    call: &Call,
    unit: &Unit,
    attempt: &str,
    settled: Settled,
) -> Outcome {
    // A unit with no operations, such as an apply, has no field to audit:
    // its path gives the evidence.
    let read = if unit.operations.is_empty() {
        Ok(None)
    } else {
        crate::read_codec(call, "audit", source, &Read::keys([unit.key.clone()])).map(Some)
    };
    let view = match read {
        Ok(view) => view,
        Err(cause) => {
            return match settled {
                Settled::NotCommitted(proof, cause) => Outcome::NotCommitted { proof, cause },
                _ => Outcome::InDoubt {
                    receipt: None,
                    next_check: next_check(),
                    cause,
                },
            };
        }
    };
    let owner = view.as_ref().and_then(|v| v.observation(&unit.key));
    let fields = images(owner, unit);
    let revision = owner.and_then(|o| o.provenance.revision);
    let verdict = judge(&fields, revision, &settled);
    let (winner, fence_generation) = match &settled {
        Settled::Fenced { winner, generation } => (winner.clone(), *generation),
        _ => (attempt.to_owned(), None),
    };
    let record = Audit {
        key: unit.key.clone(),
        attempt: winner.clone(),
        verdict,
        source: owner.map_or_else(String::new, |o| o.provenance.source.to_string()),
        revision,
        fence_generation,
        fields,
    };
    let readback = Evidence {
        revision,
        digest: owner.map(baseline_digest),
        drift: record
            .fields
            .iter()
            .filter(|f| f.standing != Standing::After)
            .map(|f| f.path.clone())
            .collect(),
        clear: Vec::new(),
        audit: Some(record),
    };
    match (verdict, settled) {
        (Verdict::Committed | Verdict::Drifted | Verdict::Integrity, _) => Outcome::Committed {
            attempt: winner,
            readback,
        },
        (Verdict::ReadbackOnly, _) => Outcome::Committed {
            attempt: attempt.to_owned(),
            readback,
        },
        (Verdict::Satisfied, _) => Outcome::Satisfied { readback },
        (Verdict::NotCommitted, Settled::NotCommitted(proof, cause)) => {
            Outcome::NotCommitted { proof, cause }
        }
        _ => Outcome::InDoubt {
            receipt: None,
            next_check: next_check(),
            cause: Problem::new(
                Class::Unavailable,
                "bigip.audit.in-doubt",
                "the path has no fence, and the readback does not show the after-image",
            )
            .delivered(bigip_call::Delivery::MaybeDelivered)
            .target(unit.key.to_string()),
        },
    }
}

/// The verdict from the three images, the revision of the read and the
/// evidence of the path.
fn judge(fields: &[FieldAudit], revision: Option<u64>, settled: &Settled) -> Verdict {
    let all = |standing: Standing| fields.iter().all(|f| f.standing == standing);
    match settled {
        Settled::Fenced { .. } if all(Standing::After) => Verdict::Committed,
        // A higher generation than the fence: a later write changed it.
        Settled::Fenced {
            generation: Some(generation),
            ..
        } if revision.is_some_and(|r| r > *generation) => Verdict::Drifted,
        Settled::Fenced { .. } => Verdict::Integrity,
        Settled::Unfenced if all(Standing::After) => Verdict::ReadbackOnly,
        Settled::Unfenced => Verdict::InDoubt,
        Settled::NotCommitted(..) if !fields.is_empty() && all(Standing::After) => {
            Verdict::Satisfied
        }
        Settled::NotCommitted(..) => Verdict::NotCommitted,
    }
}

/// The problem that stops a run whose audit found a field that does not
/// show the after-image at the generation of the fence.
#[must_use]
pub fn integrity(audit: &Audit) -> Problem {
    let fields: Vec<&str> = audit
        .fields
        .iter()
        .filter(|f| f.standing != Standing::After)
        .map(|f| f.path.as_str())
        .collect();
    Problem::new(
        Class::Integrity,
        "bigip.audit.integrity",
        format!(
            "the commit does not show the after-image in {}",
            fields.join(", ")
        ),
    )
    .target(audit.key.to_string())
}

/// The three images of each operation of the unit.
fn images(owner: Option<&Observation>, unit: &Unit) -> Vec<FieldAudit> {
    unit.operations
        .iter()
        .map(|op| {
            let after = expect(op);
            let before = expect(&Operation {
                target: op.target.clone(),
                field: op.field.clone(),
                change: op.inverse.clone(),
                inverse: op.change.clone(),
            });
            let standing = if shows(owner, &after) {
                Standing::After
            } else if shows(owner, &before) {
                Standing::Baseline
            } else {
                Standing::Other
            };
            let secret = matches!(op.change, Change::Secret(_))
                || matches!(op.inverse, Change::Secret(_) | Change::Irreversible);
            FieldAudit {
                path: match &op.field {
                    Some(field) => format!("{}.{field}", op.target),
                    None => op.target.to_string(),
                },
                baseline: describe(&before, secret),
                after: describe(&after, secret),
                current: current(owner, &after, secret),
                standing,
            }
        })
        .collect()
}

/// An image as text. A secret never shows its value, and a script body
/// shows its digest.
fn describe(expect: &Expect, secret: bool) -> String {
    match &expect.expected {
        _ if secret => "sealed".into(),
        Expected::Value(bigip_object::Value::Text(text)) if is_code(expect) => digest(text),
        Expected::Value(value) => value.to_string(),
        Expected::Null => "null".into(),
        Expected::Default => "default".into(),
        Expected::Present => "present".into(),
        Expected::Absent => "absent".into(),
        Expected::Sealed => "sealed".into(),
    }
}

/// The current value of the field of an image, as text.
fn current(owner: Option<&Observation>, expect: &Expect, secret: bool) -> String {
    let Some(object) = locate(owner, &expect.target).filter(|o| o.presence == Presence::Present)
    else {
        return "absent".into();
    };
    let Some(field) = &expect.field else {
        return "present".into();
    };
    match object.field(field) {
        _ if secret => "sealed".into(),
        FieldState::Known {
            value: bigip_object::Value::Text(text),
            ..
        } if is_code(expect) => digest(&text),
        FieldState::Known { value, .. } => value.to_string(),
        FieldState::ExplicitNull => "null".into(),
        FieldState::Unset => "default".into(),
        FieldState::Unread(_) => "unread".into(),
        FieldState::Opaque(_) => "opaque".into(),
    }
}

fn is_code(expect: &Expect) -> bool {
    expect.field.as_deref().is_some_and(|field| {
        field == crate::CODE
            || crate::content::content().form(&expect.target.kind.path(), field)
                == crate::content::ContentForm::Script
    })
}

fn digest(text: &str) -> String {
    let script = crate::content::normalise(crate::content::Normalise::Script, text);
    format!(
        "sha256:{}",
        &hex::encode(Sha256::digest(script.as_bytes()))[..16]
    )
}

#[cfg(test)]
mod tests {
    use bigip_object::{Provenance, Value};

    use super::*;

    fn pool(ratio: Option<i64>, revision: Option<u64>) -> Observation {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let mut pool = Observation::present(
            "east-a",
            key,
            Provenance {
                source: "rest".into(),
                revision,
                complete: true,
            },
        );
        if let Some(ratio) = ratio {
            pool.fields
                .insert("slow-ramp-time".into(), FieldState::explicit(ratio));
        }
        pool
    }

    fn unit(change: Change, inverse: Change) -> Unit {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let op = Operation {
            target: key.clone(),
            field: Some("slow-ramp-time".into()),
            change,
            inverse,
        };
        Unit {
            key,
            route: "route:test:1".into(),
            guarantee: crate::port::Guarantee::AtomicFenced,
            baseline: None,
            baseline_digest: String::new(),
            fence: "bigip_fence_test".into(),
            guard: vec![],
            joined: vec![],
            steps: vec![],
            footprint: vec![],
            expect: vec![expect(&op)],
            needs: vec![],
            operations: vec![op],
        }
    }

    fn ramp() -> Unit {
        unit(
            Change::Set(Value::Integer(5)),
            Change::Set(Value::Integer(1)),
        )
    }

    fn standing(current: Option<i64>) -> Standing {
        images(Some(&pool(current, Some(9))), &ramp())[0].standing
    }

    #[test]
    fn each_field_stands_at_the_after_image_the_baseline_or_neither() {
        assert_eq!(standing(Some(5)), Standing::After);
        assert_eq!(standing(Some(1)), Standing::Baseline);
        assert_eq!(standing(Some(3)), Standing::Other);
        let fields = images(Some(&pool(Some(3), None)), &ramp());
        assert_eq!(
            (&*fields[0].baseline, &*fields[0].after, &*fields[0].current),
            ("1", "5", "3")
        );
        assert_eq!(fields[0].path, "ltm pool /P/checkout.slow-ramp-time");
    }

    #[test]
    fn the_verdict_follows_the_fence_and_the_images() {
        let at = |current| images(Some(&pool(Some(current), None)), &ramp());
        let fenced = |generation| Settled::Fenced {
            winner: "run.1".into(),
            generation,
        };
        let none = || {
            Settled::NotCommitted(
                Proof::NotSent,
                Problem::new(Class::Unavailable, "bigip.attempt.not-sent", "x"),
            )
        };
        assert_eq!(judge(&at(5), Some(7), &fenced(Some(7))), Verdict::Committed);
        // A later write moved the generation past the fence.
        assert_eq!(judge(&at(3), Some(8), &fenced(Some(7))), Verdict::Drifted);
        // At the generation of the fence, the commit did not do what the
        // plan said.
        assert_eq!(judge(&at(3), Some(7), &fenced(Some(7))), Verdict::Integrity);
        // Without a generation, a later write cannot be told apart.
        assert_eq!(judge(&at(3), None, &fenced(None)), Verdict::Integrity);
        assert_eq!(
            judge(&at(5), None, &Settled::Unfenced),
            Verdict::ReadbackOnly
        );
        assert_eq!(judge(&at(3), None, &Settled::Unfenced), Verdict::InDoubt);
        assert_eq!(judge(&at(5), None, &none()), Verdict::Satisfied);
        assert_eq!(judge(&at(1), None, &none()), Verdict::NotCommitted);
        assert_eq!(judge(&at(3), None, &none()), Verdict::NotCommitted);
    }

    #[test]
    fn an_audit_never_shows_a_secret_or_a_whole_script() {
        let secret = unit(
            Change::Secret(
                bigip_call::secret::SecretToken::new("vault-key").expect("a valid token"),
            ),
            Change::Irreversible,
        );
        let fields = images(Some(&pool(Some(4), None)), &secret);
        assert_eq!(
            (&*fields[0].baseline, &*fields[0].after, &*fields[0].current),
            ("sealed", "sealed", "sealed")
        );
        let key = ObjectRef::new("ltm/rule", "/P/redirect");
        let body = "when HTTP_REQUEST {\n    log local0. hit\n}";
        let op = Operation {
            target: key.clone(),
            field: Some(crate::CODE.into()),
            change: Change::Set(Value::Text(body.into())),
            inverse: Change::Clear,
        };
        let mut rule = Observation::present(
            "east-a",
            key.clone(),
            Provenance {
                source: "tmsh".into(),
                revision: None,
                complete: true,
            },
        );
        rule.fields.insert(
            crate::CODE.into(),
            FieldState::explicit(Value::Text(format!("{body}\n").into())),
        );
        let code = Unit {
            key,
            operations: vec![op.clone()],
            expect: vec![expect(&op)],
            ..ramp()
        };
        let fields = images(Some(&rule), &code);
        assert_eq!(fields[0].standing, Standing::After);
        assert!(fields[0].after.starts_with("sha256:"));
        assert_eq!(fields[0].after, fields[0].current);
    }
}
