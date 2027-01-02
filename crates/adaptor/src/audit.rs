// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The audit after a recovery. For each field of a unit it compares three
//! images: the baseline, the after-image of the plan and the current value.
//! The fence tells which attempt committed; the audit tells what the device
//! now holds.

use bigip_call::{Call, Class, Problem};
use bigip_object::{Address, FieldState, ObjectRef, Observation, Presence, Value};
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
    /// It shows the after-image in another form.
    AnotherForm,
    /// The readback cannot show the value.
    NotProven,
}

impl Standing {
    const fn as_str(self) -> &'static str {
        match self {
            Self::After => "after",
            Self::Baseline => "baseline",
            Self::Other => "other",
            Self::AnotherForm => "another-form",
            Self::NotProven => "not-proven",
        }
    }

    /// Whether the readback shows another value than the after-image.
    const fn differs(self) -> bool {
        matches!(self, Self::Baseline | Self::Other)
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
    let mut fields = images(owner, unit);
    // The creates of which the readback shows no field.
    let mut hidden = Vec::new();
    if !matches!(settled, Settled::Fenced { .. }) {
        for create in created(owner, unit) {
            let shown = |f: &FieldAudit| f.standing != Standing::NotProven;
            if !create.is_empty() && !create.iter().any(shown) {
                hidden.extend(create.iter().map(|f| f.path.clone()));
            }
            fields.extend(create);
        }
    }
    let revision = owner.and_then(|o| o.provenance.revision);
    let verdict = match judge(&fields, revision, &settled) {
        Verdict::ReadbackOnly if !hidden.is_empty() => Verdict::InDoubt,
        verdict => verdict,
    };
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
    let drift: Vec<String> = record
        .fields
        .iter()
        .filter(|f| f.standing.differs())
        .map(|f| f.path.clone())
        .collect();
    let why = if drift.is_empty() {
        format!("cannot show {}", hidden.join(", "))
    } else {
        format!(
            "does not show the after-image: {} differs",
            drift.join(", ")
        )
    };
    let readback = Evidence {
        revision,
        digest: owner.map(baseline_digest),
        drift,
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
                format!("the path has no fence, and the readback {why}"),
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
        Settled::Unfenced if !fields.iter().any(|f| f.standing.differs()) => Verdict::ReadbackOnly,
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
            let before = expect(&reversed(op));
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

/// The outcome of an attempt whose reply was lost, on a path without a fence,
/// when the readback `shown` has no drift. That readback looks for a created
/// object by its name only, so a unit with a create needs the audit too.
pub(crate) fn settle(
    source: &dyn Source,
    call: &Call,
    unit: &Unit,
    attempt: &str,
    mut shown: Evidence,
) -> Outcome {
    let creates = |op: &Operation| matches!(op.change, Change::Create(_));
    if unit.each().any(|one| one.operations.iter().any(creates)) {
        let mut whole: Option<Audit> = None;
        for one in unit.each() {
            match audit(source, call, one, attempt, Settled::Unfenced) {
                Outcome::Committed { readback, .. } => match (&mut whole, readback.audit) {
                    (Some(whole), Some(next)) => whole.fields.extend(next.fields),
                    (whole, next) => *whole = next,
                },
                other => return other,
            }
        }
        shown.audit = whole;
    }
    Outcome::Committed {
        attempt: attempt.into(),
        readback: shown,
    }
}

/// The outcome of a switch whose fence names `winner`: the audit of the unit
/// and of each joined unit. The verdict is the first that is not `committed`.
pub(crate) fn fenced(
    source: &dyn Source,
    call: &Call,
    unit: &Unit,
    attempt: &str,
    winner: &str,
) -> Outcome {
    let mut whole: Option<Evidence> = None;
    for one in unit.each() {
        let settled = Settled::Fenced {
            winner: winner.to_owned(),
            generation: None,
        };
        let readback = match audit(source, call, one, attempt, settled) {
            Outcome::Committed { readback, .. } => readback,
            other => return other,
        };
        let Some(whole) = &mut whole else {
            whole = Some(readback);
            continue;
        };
        whole.drift.extend(readback.drift);
        if let (Some(whole), Some(next)) = (&mut whole.audit, readback.audit) {
            whole.fields.extend(next.fields);
            if whole.verdict == Verdict::Committed {
                whole.verdict = next.verdict;
            }
        }
    }
    // `each` gives at least the unit itself.
    whole.map_or_else(
        || audit(source, call, unit, attempt, Settled::Unfenced),
        |readback| Outcome::Committed {
            attempt: winner.to_owned(),
            readback,
        },
    )
}

/// Whether the device shows no change of the unit and its joined units: no
/// operation shows its after-image, except one that equals the baseline.
pub(crate) fn untouched(source: &dyn Source, call: &Call, unit: &Unit) -> Result<bool, Problem> {
    for one in unit.each().filter(|one| !one.operations.is_empty()) {
        let view = crate::read_codec(call, "readback", source, &Read::keys([one.key.clone()]))?;
        let owner = view.observation(&one.key);
        let changed =
            |op: &Operation| shows(owner, &expect(op)) && !shows(owner, &expect(&reversed(op)));
        if one.operations.iter().any(changed) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The operation that restores the baseline.
fn reversed(op: &Operation) -> Operation {
    Operation {
        target: op.target.clone(),
        field: op.field.clone(),
        change: op.inverse.clone(),
        inverse: op.change.clone(),
    }
}

/// The images of each field that a create set, for each create whose object
/// is there. Without a fence, the content is the only evidence of who made it.
fn created(owner: Option<&Observation>, unit: &Unit) -> Vec<Vec<FieldAudit>> {
    unit.operations
        .iter()
        .filter_map(|op| {
            let Change::Create(fields) = &op.change else {
                return None;
            };
            let object = locate(owner, &op.target).filter(|o| o.presence == Presence::Present)?;
            let images = fields.iter().map(|(name, value)| {
                let after = Expect {
                    target: op.target.clone(),
                    field: Some(name.clone()),
                    expected: Expected::Value(value.clone()),
                };
                let secret = bigip_call::secret::is_secret(&op.target.kind.path(), name);
                let standing = if secret {
                    Standing::NotProven
                } else if shows(owner, &after) {
                    Standing::After
                } else {
                    unequal(&after, &object.field(name), value)
                };
                FieldAudit {
                    path: format!("{}.{name}", op.target),
                    baseline: "absent".into(),
                    after: describe(&after, secret),
                    current: current(owner, &after, secret),
                    standing,
                }
            });
            Some(images.collect())
        })
        .collect()
}

/// Where a field stands that does not show the value of the create.
fn unequal(after: &Expect, state: &FieldState, value: &Value) -> Standing {
    let kind = after.target.kind.path();
    let form = crate::content::content().form(&kind, after.field.as_deref().unwrap_or_default());
    let same = |got: &str| {
        // The catalogue says how the device keeps a known form, so only a
        // field without evidence can have another form.
        form == crate::content::ContentForm::Unknown && words(got) == words(&value.to_string())
    };
    // The device removes blank lines and the spaces around the lines of a
    // script.
    let lines = |text: &str| -> Vec<String> {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        lines.map(str::to_owned).collect()
    };
    match state {
        FieldState::Unread(_) => Standing::NotProven,
        FieldState::Known {
            value: Value::Text(got),
            ..
        } if is_code(after) && matches!(value, Value::Text(want) if lines(got) == lines(want)) => {
            Standing::AnotherForm
        }
        FieldState::Known { value: got, .. } if same(&got.to_string()) => Standing::AnotherForm,
        FieldState::Opaque(got) if same(got) => Standing::AnotherForm,
        FieldState::Unset if matches!(&*value.to_string(), "" | "none" | "{ }") => Standing::After,
        _ => Standing::Other,
    }
}

/// The words of a value in one spelling: without quotes and braces, the
/// partition `/Common/`, the spelling of an address and the order.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '{' | '}'))
        .filter(|word| !word.is_empty())
        .map(|word| {
            let word = word.strip_prefix("/Common/").unwrap_or(word);
            word.parse::<Address>()
                .map_or_else(|_| word.to_owned(), |address| address.to_string())
        })
        .collect();
    words.sort_unstable();
    words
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
    use std::collections::BTreeMap;

    use bigip_object::{Provenance, UnreadReason};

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
            driver: None,
            guarantee: crate::port::Guarantee::AtomicFenced,
            baseline: None,
            baseline_digest: String::new(),
            additional_baseline: None,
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
    fn a_create_without_a_fence_shows_each_field_that_it_set() {
        let created_as = |fields: &[(&str, Value)]| {
            let fields = fields.iter().map(|(n, v)| ((*n).into(), v.clone()));
            let mut unit = ramp();
            unit.operations[0].field = None;
            unit.operations[0].change = Change::Create(fields.collect::<BTreeMap<_, _>>());
            unit.operations[0].inverse = Change::Delete;
            unit
        };
        let text = |text: &str| Value::Text(text.into());
        let known = |value: Value| FieldState::explicit(value);
        let unread = FieldState::Unread(UnreadReason::Unsupported);
        let list = |items: &[&str]| Value::List(items.iter().map(|i| text(i)).collect());
        for (name, want, got, standing) in [
            (
                "slow-ramp-time",
                Value::Integer(5),
                known(Value::Integer(5)),
                Standing::After,
            ),
            (
                "slow-ramp-time",
                Value::Integer(5),
                known(Value::Integer(9)),
                Standing::Other,
            ),
            // The same value in another form.
            (
                "slow-ramp-time",
                Value::Integer(5),
                FieldState::Opaque("5".into()),
                Standing::AnotherForm,
            ),
            (
                "monitor",
                text("/Common/http"),
                known(text("http")),
                Standing::AnotherForm,
            ),
            (
                "address",
                text("2001:DB8::0:1"),
                known(text("2001:db8::1")),
                Standing::AnotherForm,
            ),
            (
                "vlans",
                list(&["/P/b", "/P/a"]),
                known(list(&["/P/a", "/P/b"])),
                Standing::AnotherForm,
            ),
            (
                "monitor",
                text("/P/a"),
                known(text("/P/b")),
                Standing::Other,
            ),
            // The device keeps a description as it is.
            (
                "description",
                text("a  b"),
                known(text("a b")),
                Standing::Other,
            ),
            ("description", text("a"), FieldState::Unset, Standing::Other),
            (
                "description",
                text("none"),
                FieldState::Unset,
                Standing::After,
            ),
            ("description", text("a"), unread, Standing::NotProven),
            (
                "password",
                text("dummy"),
                FieldState::Opaque(crate::CLEAR.into()),
                Standing::NotProven,
            ),
        ] {
            let mut object = pool(None, None);
            object.fields.insert(name.into(), got.clone());
            let audit = created(Some(&object), &created_as(&[(name, want.clone())])).remove(0);
            assert_eq!(audit[0].standing, standing, "{name} {want:?} {got:?}");
            assert!(!format!("{audit:?}").contains("dummy"));
            let settled = judge(&audit, None, &Settled::Unfenced);
            let expected = if standing == Standing::Other {
                Verdict::InDoubt
            } else {
                Verdict::ReadbackOnly
            };
            assert_eq!(settled, expected, "{name}");
        }
        let mut absent = pool(None, None);
        absent.presence = Presence::Absent;
        let unit = created_as(&[("slow-ramp-time", Value::Integer(5))]);
        assert_eq!(created(Some(&absent), &unit).len(), 0);
        assert_eq!(created(None, &unit).len(), 0);
    }

    /// A pool whose readback gives the mode and cannot give the description.
    struct Partial;

    impl Source for Partial {
        fn identity(&self, _: &Call) -> Result<crate::DeviceIdentity, Problem> {
            unreachable!("an audit reads no identity")
        }

        fn read(&self, _: &Call, _: &crate::ReadPlan) -> Result<crate::Batch, Problem> {
            let kind = bigip_object::Kind::new("ltm/pool");
            let mut input = bigip_object::Input::new(kind, "/P/checkout")
                .word("load-balancing-mode", "round-robin");
            input.not_given.insert("description".into());
            Ok(crate::Batch {
                inputs: vec![crate::Native {
                    input,
                    revision: None,
                }],
                absent: vec![],
                epochs: BTreeMap::new(),
                source: "fixture".into(),
                complete: true,
                supplied: true,
                reach: crate::Reach::Kinds,
                activations: BTreeMap::new(),
                joined: crate::Joined::default(),
            })
        }
    }

    #[test]
    fn a_create_needs_one_field_that_the_readback_shows() {
        let description = ("description", Value::from("shop"));
        let mode = ("load-balancing-mode", Value::from("round-robin"));
        for (fields, committed) in [
            (vec![], true),
            (vec![description.clone()], false),
            (vec![description, mode], true),
        ] {
            let fields = fields.into_iter().map(|(n, v)| (n.into(), v));
            let mut unit = ramp();
            unit.operations[0].field = None;
            unit.operations[0].change = Change::Create(fields.collect());
            unit.operations[0].inverse = Change::Delete;
            match audit(&Partial, &Call::new(), &unit, "run.1", Settled::Unfenced) {
                Outcome::Committed { readback, .. } => {
                    assert!(committed);
                    assert!(readback.drift.is_empty(), "{:?}", readback.drift);
                }
                Outcome::InDoubt { cause, .. } => {
                    assert!(!committed, "{cause:?}");
                    let hidden = "cannot show ltm pool /P/checkout.description";
                    assert!(cause.message.ends_with(hidden), "{}", cause.message);
                }
                other => panic!("{other:?}"),
            }
        }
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
