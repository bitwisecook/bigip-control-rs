// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one port between execution and the adaptor. A program never sees it:
//! [`Unit`], [`Receipt`] and the commit path are private to the adaptor,
//! execution and the journal.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use bigip_call::{Call, Class, DeviceIdentity, Problem, clock};
use bigip_object::{FieldState, Form, Kind, ObjectRef, Observation, Origin, Presence, Value};
use bigip_planner::{
    Change, Operation,
    parts::{is_in_text, is_made},
};
use serde_json::{Map, Value as Json, json};
use sha2::{Digest, Sha256};

use crate::{Read, Source};

/// A change set for one device: the operations of the planner and the
/// baseline of each object that they change.
#[derive(Clone, Debug)]
pub struct ChangeSet {
    /// The baselines, one for each conflict key, also of an absent object.
    pub baselines: Vec<Observation>,
    /// The semantic operations.
    pub operations: Vec<Operation>,
}

/// The driver family of a unit: the native transactions of REST and of tmsh
/// are apart, and a command of the shell or a form of the GUI is alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// REST requests.
    Rest,
    /// tmsh commands.
    Tmsh,
    /// Commands of the shell, such as those of the name server.
    Shell,
    /// Forms of the Configuration utility.
    Tmui,
}

impl Family {
    /// True for a family whose units are each alone: no native transaction
    /// carries them.
    #[must_use]
    pub fn alone(self) -> bool {
        matches!(self, Self::Shell | Self::Tmui)
    }
}

impl Family {
    /// The name of the family, as the preview of an ordered plan gives it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Tmsh => "tmsh",
            Self::Shell => "zonerunner",
            Self::Tmui => "tmui",
        }
    }
}

/// What a unit can promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guarantee {
    /// One native transaction with a fence: at most one attempt commits.
    AtomicFenced,
    /// One native transaction without a fence.
    Atomic,
    /// Each step alone.
    PerStep,
}

impl Guarantee {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AtomicFenced => "atomic-fenced",
            Self::Atomic => "atomic",
            Self::PerStep => "per-step",
        }
    }

    fn parse(text: Option<&str>) -> Self {
        match text {
            Some("atomic-fenced") => Self::AtomicFenced,
            Some("atomic") => Self::Atomic,
            _ => Self::PerStep,
        }
    }
}

/// One native step of a unit, as its codec encodes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// One REST request in the transaction.
    Rest {
        /// The method.
        method: String,
        /// The path.
        path: String,
        /// The body.
        body: Json,
    },
    /// One tmsh command in the `cli transaction`.
    Tmsh {
        /// The command.
        command: String,
    },
    /// One tmsh command in the `cli transaction` that sets one secret field.
    /// The step names the secret; the codec puts the value in the input just
    /// before the send. A preview, a journal and an error hold only the token.
    TmshSecret {
        /// The command, up to the settings: `modify ltm monitor http /P/x`. That
        /// for an entry ends in the open block of the entry.
        command: String,
        /// The other settings of the command. Only a create of an object that
        /// must have the secret, or of an entry with one, has them.
        settings: String,
        /// The option of tmsh for the field.
        option: String,
        /// The secret.
        token: bigip_call::secret::SecretToken,
    },
    /// Configuration text that `load sys config merge from-terminal` reads
    /// from tmsh input. It carries a script body, which no tmsh command
    /// carries. A merge cannot be in a `cli transaction`.
    TmshMerge {
        /// The stanzas.
        stanza: String,
    },
    /// One command of the shell of the device, with its input: a command of
    /// the name server for `ZoneRunner`. It is never in a REST or tmsh
    /// transaction.
    Shell {
        /// The command line.
        command: String,
        /// The standard input.
        input: Option<String>,
    },
    /// One form of the Configuration utility: the page that gives the form,
    /// the button, and the fields that the codec changes. The codec reads
    /// the page again before it posts, and sends every other field as the
    /// page gives it. It is never in a REST or tmsh transaction.
    Form {
        /// The page, under the pages of the GUI.
        page: String,
        /// The button that the post presses.
        button: String,
        /// The fields that the post changes, with their values.
        fields: Vec<(String, String)>,
    },
}

/// The text of a [`Step::TmshSecret`] with a value.
pub(crate) fn secret_command(command: &str, settings: &str, option: &str, value: &str) -> String {
    let space = if settings.is_empty() { "" } else { " " };
    if command.ends_with('{') {
        return format!("{command} {settings}{space}{option} {value} }} }}");
    }
    format!("{command} {{ {settings}{space}{option} {value} }}")
}

impl Step {
    /// The native form, for display only.
    #[must_use]
    pub fn native(&self) -> String {
        match self {
            Self::Rest { method, path, body } if body.is_null() => format!("{method} {path}"),
            Self::Rest { method, path, body } => format!("{method} {path} {body}"),
            Self::Tmsh { command }
            | Self::Shell {
                command,
                input: None,
            } => command.clone(),
            Self::TmshSecret {
                command,
                settings,
                option,
                token,
            } => secret_command(command, settings, option, &format!("<secret {token}>")),
            Self::TmshMerge { stanza } => format!("load sys config merge from-terminal\n{stanza}"),
            Self::Shell {
                command,
                input: Some(input),
            } => format!("{command}\n{input}"),
            Self::Form {
                page,
                button,
                fields,
            } => {
                let mut out = format!("POST {page} {button}");
                for (name, value) in fields {
                    let _ = write!(out, "\n{name}={value}");
                }
                out
            }
        }
    }

    /// True for a step that tmsh runs.
    #[must_use]
    pub fn is_tmsh(&self) -> bool {
        matches!(
            self,
            Self::Tmsh { .. } | Self::TmshSecret { .. } | Self::TmshMerge { .. }
        )
    }

    fn to_json(&self) -> Json {
        match self {
            Self::Rest { method, path, body } => {
                json!({"rest": {"method": method, "path": path, "body": body}})
            }
            Self::Tmsh { command } => json!({"tmsh": command}),
            Self::TmshSecret {
                command,
                settings,
                option,
                token,
            } => {
                let mut secret = json!({"command": command, "option": option, "token": token});
                if !settings.is_empty() {
                    secret["settings"] = json!(settings);
                }
                json!({"tmsh-secret": secret})
            }
            Self::TmshMerge { stanza } => json!({"tmsh-merge": stanza}),
            Self::Shell { command, input } => json!({"shell": command, "input": input}),
            Self::Form {
                page,
                button,
                fields,
            } => json!({"form": {"page": page, "button": button, "fields": fields}}),
        }
    }

    fn from_json(value: &Json) -> Option<Self> {
        if let Some(rest) = value.get("rest") {
            return Some(Self::Rest {
                method: rest["method"].as_str()?.into(),
                path: rest["path"].as_str()?.into(),
                body: rest["body"].clone(),
            });
        }
        if let Some(form) = value.get("form") {
            let fields = form["fields"]
                .as_array()?
                .iter()
                .map(|pair| {
                    Some((
                        pair.get(0)?.as_str()?.to_owned(),
                        pair.get(1)?.as_str()?.to_owned(),
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            return Some(Self::Form {
                page: form["page"].as_str()?.into(),
                button: form["button"].as_str()?.into(),
                fields,
            });
        }
        if let Some(command) = value.get("shell") {
            return Some(Self::Shell {
                command: command.as_str()?.into(),
                input: value["input"].as_str().map(Into::into),
            });
        }
        if let Some(secret) = value.get("tmsh-secret") {
            return Some(Self::TmshSecret {
                command: secret["command"].as_str()?.into(),
                settings: secret["settings"].as_str().unwrap_or_default().into(),
                option: secret["option"].as_str()?.into(),
                token: serde_json::from_value(secret["token"].clone()).ok()?,
            });
        }
        if let Some(stanza) = value.get("tmsh-merge") {
            return Some(Self::TmshMerge {
                stanza: stanza.as_str()?.into(),
            });
        }
        Some(Self::Tmsh {
            command: value["tmsh"].as_str()?.into(),
        })
    }
}

/// What the readback must show for one field or one object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    /// This value.
    Value(Value),
    /// An explicit null.
    Null,
    /// The default of the field.
    Default,
    /// The object exists.
    Present,
    /// The object does not exist.
    Absent,
    /// A secret that the device encrypted, or does not show.
    Sealed,
}

/// One entry of the after-image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expect {
    /// The object or part.
    pub target: ObjectRef,
    /// The field, or `None` for the presence of the object.
    pub field: Option<Box<str>>,
    /// What the readback must show.
    pub expected: Expected,
}

impl Expect {
    /// The stored form.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({
            "target": key_json(&self.target), "field": self.field.as_deref(),
            "expected": expected_json(&self.expected),
        })
    }

    /// Reads the stored form.
    #[must_use]
    pub fn from_json(value: &Json) -> Option<Self> {
        Some(Self {
            target: json_key(&value["target"])?,
            field: value["field"].as_str().map(Into::into),
            expected: json_expected(&value["expected"])?,
        })
    }
}

/// One capability record that a unit needs before `qualify` lets it go.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Need {
    /// The kind of the conflict key, such as `ltm/pool`.
    pub kind: String,
    /// The operation, such as `set-member-field`.
    pub operation: String,
    /// The route.
    pub route: String,
}

/// An additional object whose exact before-image a native step consumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeforeImage {
    /// The object read independently of the unit's conflict key.
    pub key: ObjectRef,
    /// Its observed revision when the route supplies one.
    pub revision: Option<u64>,
    /// The digest of the complete object and its parts.
    pub digest: String,
}

/// The atomic group of one device, one path and one principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// The conflict key: the canonical object that the device stores.
    pub key: ObjectRef,
    /// The opaque route, such as `route:ltm-pool-member:1`.
    pub route: String,
    /// The name of the driver that carries it, among the drivers of the device.
    /// The journal keeps it, so a recovery asks the same driver. `None` in a
    /// journal of an older version: the first driver that knows the route.
    pub driver: Option<String>,
    /// The guarantee.
    pub guarantee: Guarantee,
    /// The revision of the baseline.
    pub baseline: Option<u64>,
    /// The digest of the whole projection that the codec writes.
    pub baseline_digest: String,
    /// A separate before-image that the last read must also match.
    pub additional_baseline: Option<BeforeImage>,
    /// The name of the fence data group, from the key and the baseline.
    pub fence: String,
    /// Native steps before the fence that make the whole transaction fail
    /// when another writer took a lock of the run: the release of each lock
    /// in a switch. A codec that cannot carry them in its transaction
    /// refuses the unit.
    pub guard: Vec<Step>,
    /// The units of other keys that commit in the same native transaction:
    /// a switch of several objects. Each keeps its fence, its steps and its
    /// after-image, and goes after this unit.
    pub joined: Vec<Unit>,
    /// The native steps, in order, after the fence.
    pub steps: Vec<Step>,
    /// Each physical write of the steps, wider than the edits where the
    /// codec writes a whole object.
    pub footprint: Vec<String>,
    /// The after-image.
    pub expect: Vec<Expect>,
    /// The capability records that the unit needs.
    pub needs: Vec<Need>,
    /// The semantic operations, with their inverses.
    pub operations: Vec<Operation>,
}

impl Unit {
    /// Whether this unit needs exclusive access to the appliance while it runs.
    #[must_use]
    pub fn device_wide(&self) -> bool {
        self.needs_durable_onboarding_receipt()
            || self.each().any(|unit| {
                matches!(
                    unit.route.as_str(),
                    crate::codec::iapps::ROUTE
                        | crate::codec::iapps_lx::ROUTE
                        | crate::codec::AS3_ROUTE
                )
            })
    }

    /// Whether no later read can settle the request of this unit: a workload
    /// engine did not acknowledge it, and does not show who made a change.
    #[must_use]
    pub fn cannot_settle(&self, receipt: Option<&Receipt>) -> bool {
        matches!(
            self.route.as_str(),
            crate::codec::iapps::ROUTE | crate::codec::iapps_lx::ROUTE
        ) && matches!(
            receipt,
            None | Some(
                Receipt::Iapp {
                    acknowledged: false,
                    ..
                } | Receipt::IappCreation {
                    generation: None,
                    ..
                } | Receipt::IappReconfiguration {
                    generation: None,
                    ..
                } | Receipt::LxBlock {
                    acknowledged: false,
                    ..
                } | Receipt::LxCreation { block: None, .. }
                    | Receipt::LxInputUpdate {
                        generation: None,
                        ..
                    }
            )
        )
    }

    /// Whether a device onboarding action needs a journal that survives the executor.
    #[must_use]
    pub fn needs_durable_onboarding_receipt(&self) -> bool {
        self.each().any(|unit| {
            bigip_planner::baseline::step::is_route(&unit.route)
                || matches!(
                    unit.route.as_str(),
                    crate::codec::tmsh::PROVISION_ROUTE
                        | bigip_planner::baseline::first_contact::ROUTE
                        | bigip_planner::baseline::software::ROUTE
                        | bigip_planner::baseline::software_boot::ROUTE
                        | bigip_planner::baseline::network::ROUTE
                        | crate::codec::onboarding::ROUTE
                        | crate::codec::extensions::ROUTE
                )
        })
    }

    /// The partition of the unit.
    #[must_use]
    pub fn partition(&self) -> &str {
        bigip_planner::baseline::partition(&self.key)
            .unwrap_or_else(|| crate::lock::first_folder(&self.key))
    }

    /// The form of the fence.
    #[must_use]
    pub fn fence_form(&self) -> Fence<'_> {
        match self.fence.split_once('/') {
            _ if self.fence.is_empty() => Fence::None,
            Some((group, record)) => Fence::Record { group, record },
            None => Fence::Group(&self.fence),
        }
    }

    /// The physical writes, for the preview.
    #[must_use]
    pub fn writes(&self) -> Vec<String> {
        let mut out = self.footprint.clone();
        for unit in &self.joined {
            out.extend(unit.writes());
        }
        out
    }

    /// This unit and each joined unit, in the order of the transaction.
    pub fn each(&self) -> impl Iterator<Item = &Unit> {
        std::iter::once(self).chain(self.joined.iter())
    }

    /// The action and the object of the unit and of each joined unit, such as
    /// `apply apm profile access /P/portal`. It has no value.
    pub fn actions(&self) -> impl Iterator<Item = String> {
        self.each().map(|unit| {
            let whole = |change: &Change| match change {
                Change::Create(_) => Some("create"),
                Change::Delete => Some("delete"),
                _ => None,
            };
            let mut operations = unit.operations.iter();
            let action = if unit.route == crate::codec::rest::ACCESS_APPLY_ROUTE {
                "apply"
            } else if unit.operations.is_empty() {
                unit.needs.first().map_or("change", |need| &need.operation)
            } else {
                operations
                    .find(|op| op.target == unit.key && op.field.is_none())
                    .and_then(|op| whole(&op.change))
                    .unwrap_or("change")
            };
            format!("{action} {}", unit.key)
        })
    }

    /// The instance that a workload engine made or removed in this unit, once
    /// the commit is attributed. The engine gives a new iApps LX block its
    /// UUID, so the readback names it.
    #[must_use]
    pub fn engine_instance(&self, readback: &Evidence) -> Option<EngineInstance> {
        if self.route == crate::codec::AS3_ROUTE {
            let request = self.operations.first();
            let request = request.and_then(bigip_planner::as3::of_operation)?;
            return Some(match request.action {
                bigip_planner::as3::Action::Remove => EngineInstance::Removed(self.key.clone()),
                _ => EngineInstance::Made(self.key.clone()),
            });
        }
        if !matches!(
            self.route.as_str(),
            crate::codec::iapps::ROUTE | crate::codec::iapps_lx::ROUTE
        ) {
            return None;
        }
        let [Step::Rest { method, .. }] = self.steps.as_slice() else {
            return None;
        };
        match method.as_str() {
            "POST" => Some(EngineInstance::Made(readback.audit.as_ref()?.key.clone())),
            "DELETE" => Some(EngineInstance::Removed(self.key.clone())),
            _ => None,
        }
    }

    /// The ordered groups of the units of a switch: each run of units of one
    /// driver, in order. One group when one driver carries them.
    #[must_use]
    pub fn groups(units: Vec<Unit>) -> Vec<Vec<Unit>> {
        let mut out: Vec<Vec<Unit>> = Vec::new();
        for unit in units {
            match out.last_mut() {
                Some(group)
                    if group[0].family() == unit.family()
                        && !unit.is_alone()
                        && !group[0].is_alone() =>
                {
                    group.push(unit);
                }
                _ => out.push(vec![unit]),
            }
        }
        out
    }

    /// Whether no native transaction carries the unit with another one. A unit
    /// of the shell or of the GUI is one update, one edit of a file or one
    /// form. A merge is one load of a file, which tmsh does not take in a
    /// transaction.
    #[must_use]
    pub fn is_alone(&self) -> bool {
        let mut steps = self.each().flat_map(|one| &one.steps);
        self.family().alone() || steps.any(|step| matches!(step, Step::TmshMerge { .. }))
    }

    /// The driver family of the unit, from the form of its steps.
    #[must_use]
    pub fn family(&self) -> Family {
        let steps = || self.each().flat_map(|one| &one.steps);
        if steps().any(|s| matches!(s, Step::Shell { .. })) {
            Family::Shell
        } else if steps().any(|s| matches!(s, Step::Form { .. })) {
            Family::Tmui
        } else if steps().any(Step::is_tmsh) {
            Family::Tmsh
        } else {
            Family::Rest
        }
    }

    /// One switch of several units: the first, with the others joined. Each
    /// goes in one native transaction of the same driver.
    ///
    /// # Errors
    /// `unsupported` for units of REST and tmsh together, or for a unit that no
    /// native transaction carries: a WAF task, an apply, a declaration or a
    /// merge.
    pub fn join(units: Vec<Unit>) -> Result<Unit, Problem> {
        let mut units = units.into_iter();
        let Some(mut first) = units.next() else {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.transaction.switch",
                "a switch needs a unit",
            ));
        };
        // A unit that a native transaction carries: not a WAF task, an
        // apply, a declaration, a merge or steps that go each alone.
        let carried = |unit: &Unit| {
            !matches!(
                unit.route.as_str(),
                crate::codec::asm::ROUTE
                    | crate::codec::declared::ROUTE
                    | crate::codec::rest::ACCESS_APPLY_ROUTE
                    | crate::codec::firewall::ROUTE
            ) && unit.guarantee != Guarantee::PerStep
                && !unit.steps.iter().any(|s| {
                    matches!(
                        s,
                        Step::TmshMerge { .. } | Step::Shell { .. } | Step::Form { .. }
                    )
                })
        };
        // The driver of a unit: the REST and tmsh transactions are apart.
        for unit in units {
            if unit.family() != first.family() || !carried(&unit) || !carried(&first) {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.transaction.switch",
                    format!(
                        "{} ({}) and {} ({}) cannot commit in one native transaction: a switch goes through one driver and one route",
                        first.key, first.route, unit.key, unit.route
                    ),
                )
                .operation("execution.admit"));
            }
            // The weaker guarantee holds for the whole switch.
            if unit.guarantee != first.guarantee {
                first.guarantee = Guarantee::Atomic;
            }
            first.joined.push(unit);
        }
        Ok(first)
    }

    /// The operations that restore the baseline, in reverse order.
    #[must_use]
    pub fn inverse(&self) -> Vec<Operation> {
        self.operations
            .iter()
            .rev()
            // The delete of a new object takes its secret away too.
            .filter(|op| op.field.is_none() || op.inverse != Change::Delete)
            .map(|op| Operation {
                target: op.target.clone(),
                field: op.field.clone(),
                change: op.inverse.clone(),
                inverse: op.change.clone(),
            })
            .collect()
    }

    /// The stored form, for the journal. It is lossless.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut unit = json!({
            "key": key_json(&self.key), "route": self.route, "guarantee": self.guarantee.as_str(),
            "baseline": self.baseline, "baseline_digest": self.baseline_digest, "fence": self.fence,
            "guard": self.guard.iter().map(Step::to_json).collect::<Vec<_>>(),
            "joined": self.joined.iter().map(Unit::to_json).collect::<Vec<_>>(),
            "steps": self.steps.iter().map(Step::to_json).collect::<Vec<_>>(),
            "footprint": self.footprint,
            "expect": self.expect.iter().map(Expect::to_json).collect::<Vec<_>>(),
            "needs": self.needs.iter().map(|n| json!([n.kind, n.operation, n.route])).collect::<Vec<_>>(),
            "operations": self.operations.iter().map(operation_json).collect::<Vec<_>>(),
        });
        if let Some(driver) = &self.driver {
            unit["driver"] = json!(driver);
        }
        if let Some(before) = &self.additional_baseline {
            unit["additional_baseline"] = json!({
                "key": key_json(&before.key), "revision": before.revision, "digest": before.digest,
            });
        }
        unit
    }

    /// Names the driver of the unit and of each unit that it joins, where no
    /// driver has a name yet.
    pub(crate) fn carried_by(&mut self, name: &str) {
        self.driver.get_or_insert_with(|| name.to_owned());
        for unit in &mut self.joined {
            unit.carried_by(name);
        }
    }

    /// Reads the stored form.
    ///
    /// # Errors
    /// `integrity` for a record that does not parse.
    pub fn from_json(value: &Json) -> Result<Self, Problem> {
        Self::parse(value).ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.journal.unit",
                "the stored unit does not parse",
            )
        })
    }

    fn parse(value: &Json) -> Option<Self> {
        let text = |v: &Json| v.as_str().map(str::to_owned);
        let list = |v: &Json| v.as_array().cloned();
        Some(Self {
            key: json_key(&value["key"])?,
            route: text(&value["route"])?,
            driver: text(&value["driver"]),
            guarantee: Guarantee::parse(value["guarantee"].as_str()),
            baseline: value["baseline"].as_u64(),
            baseline_digest: text(&value["baseline_digest"])?,
            additional_baseline: match value.get("additional_baseline") {
                None => None,
                Some(before) => Some(BeforeImage {
                    key: json_key(&before["key"])?,
                    revision: match before.get("revision")? {
                        Json::Null => None,
                        revision => Some(revision.as_u64()?),
                    },
                    digest: text(&before["digest"])?,
                }),
            },
            fence: text(&value["fence"])?,
            guard: list(&value["guard"])
                .unwrap_or_default()
                .iter()
                .map(Step::from_json)
                .collect::<Option<_>>()?,
            joined: list(&value["joined"])
                .unwrap_or_default()
                .iter()
                .map(Self::parse)
                .collect::<Option<_>>()?,
            steps: list(&value["steps"])?
                .iter()
                .map(Step::from_json)
                .collect::<Option<_>>()?,
            footprint: list(&value["footprint"])?
                .iter()
                .map(text)
                .collect::<Option<_>>()?,
            expect: list(&value["expect"])?
                .iter()
                .map(Expect::from_json)
                .collect::<Option<_>>()?,
            needs: list(&value["needs"])?
                .iter()
                .map(|n| {
                    Some(Need {
                        kind: text(&n[0])?,
                        operation: text(&n[1])?,
                        route: text(&n[2])?,
                    })
                })
                .collect::<Option<_>>()?,
            operations: list(&value["operations"])?
                .iter()
                .map(json_operation)
                .collect::<Option<_>>()?,
        })
    }
}

/// The stored form of a key, with its parents.
#[must_use]
pub fn key_json(key: &ObjectRef) -> Json {
    json!({
        "kind": key.kind.path(), "name": key.name.as_deref(),
        "parent": key.parent.as_deref().map(key_json),
    })
}

/// A key from its stored form.
#[must_use]
pub fn json_key(value: &Json) -> Option<ObjectRef> {
    Some(ObjectRef {
        parent: match &value["parent"] {
            Json::Null => None,
            parent => Some(Box::new(json_key(parent)?)),
        },
        kind: Kind::new(value["kind"].as_str()?),
        name: value["name"].as_str().map(Into::into),
    })
}

/// The lossless stored form of a value: the variant and its text.
#[must_use]
pub fn tagged(value: &Value) -> Json {
    match value {
        Value::Text(text) => json!({"text": text}),
        Value::Integer(n) => json!({"integer": n}),
        Value::Flag(b) => json!({"flag": b}),
        Value::Address(a) => json!({"address": a.to_string()}),
        Value::Endpoint(e) => json!({"endpoint": e.to_string()}),
        Value::List(items) => json!({"list": items.iter().map(tagged).collect::<Vec<_>>()}),
    }
}

/// A value from its lossless stored form.
#[must_use]
pub fn untagged(value: &Json) -> Option<Value> {
    let (tag, inner) = value.as_object()?.iter().next()?;
    Some(match tag.as_str() {
        "text" => Value::Text(inner.as_str()?.into()),
        "integer" => Value::Integer(inner.as_i64()?),
        "flag" => Value::Flag(inner.as_bool()?),
        "address" => Value::Address(inner.as_str()?.parse().ok()?),
        "endpoint" => Value::Endpoint(inner.as_str()?.parse().ok()?),
        "list" => Value::List(
            inner
                .as_array()?
                .iter()
                .map(untagged)
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn expected_json(expected: &Expected) -> Json {
    match expected {
        Expected::Value(value) => json!({"value": tagged(value)}),
        Expected::Null => json!("null"),
        Expected::Default => json!("default"),
        Expected::Present => json!("present"),
        Expected::Absent => json!("absent"),
        Expected::Sealed => json!("sealed"),
    }
}

fn json_expected(value: &Json) -> Option<Expected> {
    Some(match value.as_str() {
        Some("null") => Expected::Null,
        Some("default") => Expected::Default,
        Some("present") => Expected::Present,
        Some("absent") => Expected::Absent,
        Some("sealed") => Expected::Sealed,
        _ => Expected::Value(untagged(value.get("value")?)?),
    })
}

pub(crate) fn change_json(change: &Change) -> Json {
    match change {
        Change::Set(value) => json!({"set": tagged(value)}),
        Change::Null => json!("null"),
        Change::Clear => json!("clear"),
        Change::Delete => json!("delete"),
        Change::Create(fields) => json!({"create": fields
            .iter()
            .map(|(name, value)| (name.to_string(), tagged(value)))
            .collect::<Map<_, _>>()}),
        Change::Secret(token) => json!({"secret": token}),
        Change::Irreversible => json!("irreversible"),
    }
}

fn json_change(value: &Json) -> Option<Change> {
    Some(match value.as_str() {
        Some("null") => Change::Null,
        Some("clear") => Change::Clear,
        Some("delete") => Change::Delete,
        Some("irreversible") => Change::Irreversible,
        _ => match value.as_object()?.iter().next()? {
            (tag, inner) if tag == "set" => Change::Set(untagged(inner)?),
            (tag, inner) if tag == "secret" => {
                Change::Secret(serde_json::from_value(inner.clone()).ok()?)
            }
            (tag, inner) if tag == "create" => Change::Create(
                inner
                    .as_object()?
                    .iter()
                    .map(|(name, value)| Some((name.as_str().into(), untagged(value)?)))
                    .collect::<Option<BTreeMap<_, _>>>()?,
            ),
            _ => return None,
        },
    })
}

fn operation_json(op: &Operation) -> Json {
    json!({
        "target": key_json(&op.target), "field": op.field.as_deref(),
        "change": change_json(&op.change), "inverse": change_json(&op.inverse),
    })
}

fn json_operation(value: &Json) -> Option<Operation> {
    Some(Operation {
        target: json_key(&value["target"])?,
        field: value["field"].as_str().map(Into::into),
        change: json_change(&value["change"])?,
        inverse: json_change(&value["inverse"])?,
    })
}

/// A value in its display form, for a preview.
#[must_use]
pub fn value_json(value: &Value) -> Json {
    match value {
        Value::Integer(n) => json!(n),
        Value::Flag(b) => json!(b),
        Value::List(items) => json!(items.iter().map(value_json).collect::<Vec<_>>()),
        other => json!(other.to_string()),
    }
}

/// A value from its display form.
#[must_use]
pub fn json_value(value: &Json) -> Value {
    match value {
        Json::Number(n) => n
            .as_i64()
            .map_or_else(|| Value::Text(n.to_string().into()), Value::Integer),
        Json::Bool(b) => Value::Flag(*b),
        Json::String(s) => Value::Text(s.as_str().into()),
        Json::Array(items) => Value::List(items.iter().map(json_value).collect()),
        other => Value::Text(other.to_string().into()),
    }
}

/// The digest of the baseline of an object: its presence, its revision, and
/// each field of it and of its parts. A write of a part writes the whole
/// object, so two writers of the same object make the same fence.
#[must_use]
pub fn baseline_digest(object: &Observation) -> String {
    let mut hash = Sha256::new();
    hash.update(object.provenance.revision.unwrap_or_default().to_be_bytes());
    feed(&mut hash, object);
    hex::encode(hash.finalize())
}

/// Whether two reads of an object show the same baseline.
///
/// A second driver gives the fields that the first one does not have, and it can
/// fail in one of the reads. If the first driver gives the same revision both
/// times, the fields that only another driver can give do not show a change.
#[must_use]
pub fn same_baseline(one: &Observation, other: &Observation) -> bool {
    if baseline_digest(one) == baseline_digest(other) {
        return true;
    }
    one.provenance.revision.is_some() && one.provenance == other.provenance && agree(one, other)
}

/// As [`same_baseline`], without the fields that one read has from another driver
/// than the other read.
fn agree(one: &Observation, other: &Observation) -> bool {
    let known = crate::schema().get(&one.key.kind);
    let is_kept = |name: &str| {
        let unread = |object: &Observation| {
            let state = object.fields.get(name);
            state.is_none_or(|state| matches!(state, FieldState::Unread(_)))
        };
        let extra = |object: &Observation| object.sources.contains_key(name);
        !(unread(one) && (unread(other) || extra(other)) || unread(other) && extra(one))
    };
    let left_out: Vec<&Kind> = known
        .into_iter()
        .flat_map(|known| &known.fields)
        .filter(|field| !is_kept(&field.name))
        .filter_map(|field| match &field.form {
            Form::Parts(kind) => Some(kind),
            _ => None,
        })
        .collect();
    let content = |object: &Observation| {
        let mut object = object.clone();
        object.fields.retain(|name, _| is_kept(name));
        object.parts.clear();
        content_digest(&object)
    };
    let parts = |object: &'_ Observation| {
        let parts = object.parts.iter();
        let parts = parts.filter(|(_, part)| !is_made(part) && !left_out.contains(&&part.key.kind));
        parts
            .map(|(name, part)| (name.clone(), part.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let (own, others) = (parts(one), parts(other));
    content(one) == content(other)
        && own.len() == others.len()
        && own
            .iter()
            .all(|(name, part)| others.get(name).is_some_and(|other| agree(part, other)))
}

/// The digest of the content of an object and its parts, without the
/// revision: a write elsewhere on the device does not change it. It names a
/// staged copy.
#[must_use]
pub fn content_digest(object: &Observation) -> String {
    let mut hash = Sha256::new();
    feed(&mut hash, object);
    hex::encode(hash.finalize())
}

fn feed(hash: &mut Sha256, object: &Observation) {
    hash.update(object.key.to_string());
    hash.update(format!("{:?}", object.presence));
    for (name, state) in &object.fields {
        if is_monitor_result(&object.key.kind, name, state) {
            continue;
        }
        hash.update(name.as_bytes());
        hash.update(format!("{state:?}"));
    }
    // The next answer of DNS can change the entries that the device made. The
    // text of the owner has the entries that are in it.
    let own = |part: &&Observation| !is_made(part) && !is_in_text(&part.key.kind);
    for part in object.parts.values().filter(own) {
        feed(hash, part);
    }
}

/// Whether a field has the result of a monitor. It changes with no write, so it
/// is no part of the baseline (LAB-86). Only `user-down` is a setting.
pub(crate) fn is_monitor_result(kind: &Kind, name: &str, state: &FieldState) -> bool {
    name == "state"
        && matches!(kind.path().as_str(), "ltm/pool/members" | "ltm/node")
        && !matches!(state, FieldState::Opaque(text) if **text == *"user-down")
        && !matches!(state.value(), Some(Value::Text(text)) if **text == *"user-down")
}

/// The start of the name of each fence of a key. A source without a
/// revision lists the fences of a key by it, and uses their names as the
/// epoch of the baseline.
#[must_use]
pub fn fence_prefix(key: &ObjectRef) -> String {
    format!(
        "bigip_fence_{}_",
        &hex::encode(Sha256::digest(key.to_string()))[..12]
    )
}

/// The refusal of a unit with a [guard](Unit::guard) on a route that is not a
/// native transaction: the guard would not make its change fail.
#[must_use]
pub fn unguarded(unit: &Unit) -> Option<Outcome> {
    (!unit.guard.is_empty()).then(|| Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause: Problem::new(
            Class::Unsupported,
            "bigip.units.guard",
            format!(
                "the route {} is not a native transaction, so it cannot check the locks of a switch",
                unit.route
            ),
        )
        .operation("adaptor.submit"),
    })
}

/// The name of the fence of a key and its baseline.
#[must_use]
pub fn fence_name(key: &ObjectRef, digest: &str) -> String {
    format!(
        "{}{}",
        fence_prefix(key),
        &hex::encode(Sha256::digest(format!("{key}|{digest}")))[..16]
    )
}

/// The data group that a provider makes in a partition, before a session
/// whose role cannot make data groups writes there. Each fence of such a
/// session is a record in it.
pub const FENCE_GROUP: &str = "bigip_fences";

/// The form of the fence of a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fence<'a> {
    /// No fence: the role of the session can make neither a data group nor
    /// a record.
    None,
    /// A data group of its own, with one record: the attempt and the run.
    Group(&'a str),
    /// A record in a data group that the provider made. Its data is the
    /// attempt and the run.
    Record {
        /// The data group, in the partition of the unit.
        group: &'a str,
        /// The record, named as a fence of its own would be.
        record: &'a str,
    },
}

/// The data of a fence record: the attempt and the run, each in hex, so
/// that neither tmsh nor the options of a REST request need quotes.
#[must_use]
pub fn fence_record_data(attempt: &str, run: &str) -> String {
    format!("{}.{}", hex::encode(attempt), hex::encode(run))
}

/// The attempt and the run in the data of a fence record.
#[must_use]
pub fn read_fence_record_data(data: &str) -> Option<(String, String)> {
    let (attempt, run) = data.trim_matches('"').split_once('.')?;
    let text = |hex_text: &str| String::from_utf8(hex::decode(hex_text).ok()?).ok();
    Some((text(attempt)?, text(run)?))
}

impl Fence<'_> {
    /// The name that a refusal of the device names when the fence exists:
    /// the data group or the record.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::None => "",
            Self::Group(name) => name,
            Self::Record { record, .. } => record,
        }
    }
}

/// The epoch of a key from the names of its fences: two reads with the same
/// fences give the same epoch, and each commit adds a fence.
#[must_use]
pub fn fence_epoch<'a>(names: impl IntoIterator<Item = &'a str>) -> u64 {
    // The last part of each name: REST gives `name`, tmsh a path.
    let mut names: Vec<&str> = names
        .into_iter()
        .map(|name| name.rsplit('/').next().unwrap_or(name))
        .collect();
    names.sort_unstable();
    let digest = Sha256::digest(names.join("\n"));
    u64::from_be_bytes(digest[..8].try_into().unwrap_or_default())
}

/// The receipt of one step that a REST transaction queued.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueReceipt {
    /// The index of the step in the unit; the fence is step 0.
    pub step: usize,
    /// The order of evaluation that the device gave the step, if it gave one.
    pub order: Option<u64>,
}

/// What the driver knows about an attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receipt {
    /// A REST transaction.
    Rest {
        /// Its ID.
        transaction: u64,
        /// Each step that the device queued, in order.
        queue: Vec<QueueReceipt>,
        /// True once the commit was sent, or possibly sent.
        commit_sent: bool,
        /// The time just before the commit was sent, in seconds since the
        /// epoch. An older journal does not have it.
        at: Option<u64>,
    },
    /// A tmsh `cli transaction`.
    Tmsh {
        /// True once the `submit` line was sent, or possibly sent.
        submit_sent: bool,
    },
    /// A request of the Declarative API. The device gives no task for it.
    Declaration {
        /// True once the request was sent, or possibly sent.
        sent: bool,
    },
    /// A possibly submitted Declarative API replacement.
    DeclarationReplacement {
        /// The member and running build recorded before the PUT. An invalid
        /// identity in a stored replacement receipt cannot settle the attempt.
        device: Option<DeviceIdentity>,
    },
    /// A possibly submitted Declarative API delete pinned to its appliance.
    DeclarationRetirement {
        /// The appliance and software observed immediately before submission.
        device: DeviceIdentity,
    },
    /// An iApps LX package submission.
    ExtensionPackage {
        /// The task on the same authority, when the response gave it.
        task: Option<crate::baseline::TaskId>,
        /// The member and build before submission. Older receipts lack this evidence.
        device: Option<DeviceIdentity>,
        /// The file identity and change time of the private RPM copy, read
        /// after its digest matched. A removal and an older receipt have none.
        custody: Option<String>,
        /// True once this may have been submitted.
        sent: bool,
    },
    /// An iApp service retirement, or a legacy creation receipt.
    Iapp {
        /// The request may have been sent.
        sent: bool,
        /// The response accepted the change.
        acknowledged: bool,
    },
    /// A classic iApp creation with a generation from the POST reply.
    IappCreation {
        /// The request may have been sent.
        sent: bool,
        /// The generation identified by the reply, when attributable.
        generation: Option<u64>,
    },
    /// A classic iApp reconfiguration with a generation from the PATCH reply.
    IappReconfiguration {
        /// The request may have been sent.
        sent: bool,
        /// The generation identified by the reply, when attributable.
        generation: Option<u64>,
    },
    /// An iApps LX workload block submission.
    LxBlock {
        /// The request may have been sent.
        sent: bool,
        /// The response accepted the change and identified the block.
        acknowledged: bool,
    },
    /// Creation of an iApps LX block with a device-assigned UUID.
    LxCreation {
        /// The acknowledged block, when its response identified it.
        block: Option<bigip_application::iapps_lx::BlockId>,
        /// The request may have been sent.
        sent: bool,
    },
    /// A protected input update on an existing iApps LX instance.
    LxInputUpdate {
        /// The generation that the PATCH acknowledged, if reported.
        generation: Option<u64>,
        /// The steady state that must be observed after the update.
        state: bigip_application::iapps_lx::State,
        /// The request may have been sent.
        sent: bool,
    },
    /// One native provisioning command.
    Provisioning {
        /// The request may have been sent.
        sent: bool,
        /// The native command returned success before readback.
        acknowledged: bool,
    },
    /// A Declarative Onboarding submission.
    Onboarding {
        /// The UUID from the response to this attempt.
        task: Option<crate::baseline::onboarding::TaskId>,
        /// The member and running build reviewed before submission.
        device: Option<DeviceIdentity>,
        /// The digest of the device before the submission, to settle a
        /// deployment that DO rolled back.
        before: Option<String>,
        /// True once the submission was sent, or possibly sent.
        sent: bool,
    },
    /// A request for an AS3 tenant.
    As3 {
        /// The task, when the reply gave it.
        task: Option<String>,
        /// The member and the running build before the request.
        device: Option<DeviceIdentity>,
        /// The request may have been sent.
        sent: bool,
        /// The time of the request, in seconds since the Unix epoch.
        at: Option<u64>,
        /// The partitions before the request. An earlier version has none.
        partitions: Option<std::collections::BTreeSet<String>>,
        /// What was there before, if the deployment has temporary files.
        before: Option<bigip_planner::as3::files::FilesBefore>,
        /// The temporary files, after the request had a result.
        files: Vec<bigip_planner::as3::files::TemporaryFile>,
    },
    /// A WAF bulk task.
    WafBulk {
        /// The ID of the task, empty until the device gives it.
        task: String,
        /// True once the task was sent, or possibly sent.
        sent: bool,
    },
    /// An apply cycle, such as an access policy apply. It is never sent
    /// again.
    Apply {
        /// The object that the apply makes active.
        owner: ObjectRef,
        /// The task of the apply, if the device gave one.
        task: Option<String>,
        /// The active revision before the apply.
        active_before: Option<u64>,
        /// True once the apply was sent, or possibly sent.
        sent: bool,
        /// The time just before the commit of an apply in a REST transaction
        /// was sent, in seconds since the epoch.
        at: Option<u64>,
    },
    /// A merge of configuration text.
    Merge {
        /// The objects of the merge, which the readback reads.
        objects: Vec<ObjectRef>,
        /// True once the merge was sent, or possibly sent.
        sent: bool,
    },
    /// A possibly submitted software install pinned to its appliance.
    SoftwareInstall {
        /// The member and running build, if recorded before the command.
        device: Option<DeviceIdentity>,
        /// The install command returned its expected acknowledgement.
        acknowledged: bool,
    },
    /// A possibly submitted device step, bound to its appliance.
    DeviceStep {
        /// The member and running build, recorded before the command.
        device: Option<DeviceIdentity>,
        /// The command returned its expected acknowledgement.
        acknowledged: bool,
        /// What the step read just before the command, if only a comparison
        /// can show its result.
        witness: Option<String>,
    },
    /// One command outside a transaction.
    Single {
        /// The index of the step.
        step: usize,
        /// True once the command was sent, or possibly sent.
        sent: bool,
    },
    /// The save of a form of the GUI. Nothing revokes it, so a readback
    /// proves it dead only after the request limit of the device from the
    /// send.
    Form {
        /// The time of the send, in seconds since the Unix epoch.
        at: u64,
        /// True once the form was sent, or possibly sent.
        sent: bool,
    },
}

// Older install codecs hold this step in doubt and accept only step 2.
const DEVICE_RECEIPT_STEP: u64 = 3;

impl Receipt {
    /// True when a change was sent, or possibly sent: the attempt then goes
    /// to `resolve` and is never sent again.
    #[must_use]
    pub fn sent(&self) -> bool {
        match self {
            Self::Rest { commit_sent, .. } => *commit_sent,
            Self::Tmsh { submit_sent } => *submit_sent,
            Self::DeclarationReplacement { .. }
            | Self::DeclarationRetirement { .. }
            | Self::SoftwareInstall { .. }
            | Self::DeviceStep { .. } => true,
            Self::Declaration { sent }
            | Self::ExtensionPackage { sent, .. }
            | Self::Iapp { sent, .. }
            | Self::IappCreation { sent, .. }
            | Self::IappReconfiguration { sent, .. }
            | Self::LxBlock { sent, .. }
            | Self::LxCreation { sent, .. }
            | Self::LxInputUpdate { sent, .. }
            | Self::Provisioning { sent, .. }
            | Self::Onboarding { sent, .. }
            | Self::As3 { sent, .. }
            | Self::WafBulk { sent, .. }
            | Self::Apply { sent, .. }
            | Self::Merge { sent, .. }
            | Self::Single { sent, .. }
            | Self::Form { sent, .. } => *sent,
        }
    }

    /// The stored form.
    #[must_use]
    pub fn to_json(&self) -> Json {
        match self {
            Self::Rest {
                transaction,
                queue,
                commit_sent,
                at,
            } => json!({"rest": {
                "transaction": transaction,
                "queue": queue.iter().map(|q| json!({"step": q.step, "order": q.order})).collect::<Vec<_>>(),
                "commit_sent": commit_sent, "at": at,
            }}),
            Self::Tmsh { submit_sent } => json!({"tmsh": {"submit_sent": submit_sent}}),
            Self::Declaration { sent } => json!({"declaration": {"sent": sent}}),
            // Older readers still recognize a possible send under this tag.
            Self::DeclarationReplacement { device } => json!({"declaration": {
                "sent": true, "replacement_device": device,
            }}),
            Self::DeclarationRetirement { device } => json!({"declaration_retirement": device}),
            Self::ExtensionPackage {
                task,
                device,
                custody,
                sent,
            } => json!({"extension_package": {
                "task": task.as_ref().map(crate::baseline::TaskId::as_str), "device": device,
                "custody": custody, "sent": sent,
            }}),
            Self::Iapp { sent, acknowledged } => json!({"iapp": {
                "sent": sent, "acknowledged": acknowledged,
            }}),
            Self::IappCreation { sent, generation } => json!({"iapp_creation": {
                "sent": sent, "generation": generation,
            }}),
            Self::IappReconfiguration { sent, generation } => json!({"iapp_reconfiguration": {
                "sent": sent, "generation": generation,
            }}),
            Self::LxBlock { sent, acknowledged } => json!({"lx_block": {
                "sent": sent, "acknowledged": acknowledged,
            }}),
            Self::LxCreation { block, sent } => json!({"lx_creation": {
                "block": block, "sent": sent,
            }}),
            Self::LxInputUpdate {
                generation,
                state,
                sent,
            } => json!({"lx_input_update": {
                "generation": generation, "state": state, "sent": sent,
            }}),
            Self::Provisioning { sent, acknowledged } => json!({"provisioning": {
                "sent": sent, "acknowledged": acknowledged,
            }}),
            Self::Onboarding {
                task,
                device,
                before,
                sent,
            } => json!({"onboarding": {
                "task": task.as_ref().map(crate::baseline::onboarding::TaskId::as_str),
                "device": device, "before": before, "sent": sent,
            }}),
            Self::As3 { .. } => as3_receipt_json(self),
            Self::WafBulk { task, sent } => json!({"waf_bulk": {"task": task, "sent": sent}}),
            Self::Apply {
                owner,
                task,
                active_before,
                sent,
                at,
            } => json!({"apply": {
                "owner": key_json(owner), "task": task,
                "active_before": active_before, "sent": sent, "at": at,
            }}),
            Self::Merge { objects, sent } => json!({"merge": {
                "objects": objects.iter().map(key_json).collect::<Vec<_>>(), "sent": sent,
            }}),
            Self::SoftwareInstall {
                device,
                acknowledged,
            } => json!({"single": {
                "step": DEVICE_RECEIPT_STEP, "sent": true,
                "software_install": {"device": device, "acknowledged": acknowledged},
            }}),
            Self::DeviceStep {
                device,
                acknowledged,
                witness,
            } => json!({"single": {
                "step": DEVICE_RECEIPT_STEP, "sent": true,
                "device_step": {"device": device, "acknowledged": acknowledged, "witness": witness},
            }}),
            Self::Single { step, sent } => json!({"single": {"step": step, "sent": sent}}),
            Self::Form { at, sent } => json!({"form": {"at": at, "sent": sent}}),
        }
    }

    /// Reads the stored form.
    #[must_use]
    pub fn from_json(value: &Json) -> Option<Self> {
        let (tag, body) = value.as_object()?.iter().next()?;
        let sent = |field: &str| body[field].as_bool();
        let generation = || match body.get("generation")? {
            Json::Null => Some(None),
            value => Some(Some(value.as_u64()?)),
        };
        Some(match tag.as_str() {
            "rest" => Self::Rest {
                transaction: body["transaction"].as_u64()?,
                queue: match body.get("queue") {
                    None => Vec::new(),
                    Some(queue) => queue
                        .as_array()?
                        .iter()
                        .map(|q| {
                            Some(QueueReceipt {
                                step: usize::try_from(q["step"].as_u64()?).ok()?,
                                order: q["order"].as_u64(),
                            })
                        })
                        .collect::<Option<_>>()?,
                },
                commit_sent: sent("commit_sent")?,
                at: body["at"].as_u64(),
            },
            "tmsh" => Self::Tmsh {
                submit_sent: sent("submit_sent")?,
            },
            "declaration" => read_declaration_receipt(body)?,
            "declaration_retirement" => Self::DeclarationRetirement {
                device: read_appliance_identity(body)?,
            },
            "extension_package" => Self::ExtensionPackage {
                task: match &body["task"] {
                    Json::Null => None,
                    id => Some(crate::baseline::TaskId::parse(id.as_str()?).ok()?),
                },
                device: read_appliance_identity(&body["device"]),
                custody: body["custody"].as_str().map(str::to_owned),
                sent: sent("sent")?,
            },
            "iapp" => Self::Iapp {
                sent: sent("sent")?,
                acknowledged: body["acknowledged"].as_bool()?,
            },
            "iapp_creation" => Self::IappCreation {
                sent: sent("sent")?,
                generation: generation()?,
            },
            "iapp_reconfiguration" => Self::IappReconfiguration {
                sent: sent("sent")?,
                generation: generation()?,
            },
            "lx_block" => Self::LxBlock {
                sent: sent("sent")?,
                acknowledged: body["acknowledged"].as_bool()?,
            },
            "lx_creation" => Self::LxCreation {
                block: match body.get("block")? {
                    Json::Null => None,
                    id => Some(bigip_application::iapps_lx::BlockId::parse(id.as_str()?).ok()?),
                },
                sent: sent("sent")?,
            },
            "lx_input_update" => Self::LxInputUpdate {
                generation: generation()?,
                state: serde_json::from_value(body.get("state")?.clone()).ok()?,
                sent: sent("sent")?,
            },
            "provisioning" => read_provisioning_receipt(body)?,
            "onboarding" => read_onboarding_receipt(body)?,
            "as3" => read_as3_receipt(body)?,
            "waf_bulk" => Self::WafBulk {
                task: body["task"].as_str()?.to_owned(),
                sent: sent("sent")?,
            },
            "apply" => Self::Apply {
                owner: json_key(&body["owner"])?,
                task: body["task"].as_str().map(str::to_owned),
                active_before: body["active_before"].as_u64(),
                sent: sent("sent")?,
                at: body["at"].as_u64(),
            },
            "merge" => Self::Merge {
                objects: body["objects"]
                    .as_array()?
                    .iter()
                    .map(json_key)
                    .collect::<Option<_>>()?,
                sent: sent("sent")?,
            },
            "single" => read_single_receipt(body)?,
            "form" => Self::Form {
                at: body["at"].as_u64()?,
                sent: sent("sent")?,
            },
            _ => return None,
        })
    }
}

fn as3_receipt_json(receipt: &Receipt) -> Json {
    let Receipt::As3 {
        task,
        device,
        sent,
        at,
        partitions,
        before,
        files,
    } = receipt
    else {
        return Json::Null;
    };
    json!({"as3": {
        "task": task, "device": device, "sent": sent, "at": at, "partitions": partitions,
        "before": before, "files": files,
    }})
}

fn read_as3_receipt(body: &Json) -> Option<Receipt> {
    Some(Receipt::As3 {
        task: body["task"].as_str().map(str::to_owned),
        device: read_appliance_identity(&body["device"]),
        sent: body["sent"].as_bool()?,
        at: body["at"].as_u64(),
        partitions: serde_json::from_value(body["partitions"].clone()).ok()?,
        before: serde_json::from_value(body["before"].clone()).ok()?,
        files: serde_json::from_value(body["files"].clone()).ok()?,
    })
}

fn read_provisioning_receipt(body: &Json) -> Option<Receipt> {
    let sent = body["sent"].as_bool()?;
    let acknowledged = body["acknowledged"].as_bool()?;
    (sent || !acknowledged).then_some(Receipt::Provisioning { sent, acknowledged })
}

fn read_single_receipt(body: &Json) -> Option<Receipt> {
    if let Some(install) = body.get("software_install") {
        return Some(Receipt::SoftwareInstall {
            device: read_appliance_identity(&install["device"]),
            acknowledged: body["step"].as_u64() == Some(DEVICE_RECEIPT_STEP)
                && body["sent"].as_bool() == Some(true)
                && install["acknowledged"].as_bool() == Some(true),
        });
    }
    if let Some(step) = body.get("device_step") {
        return Some(Receipt::DeviceStep {
            device: read_appliance_identity(&step["device"]),
            acknowledged: body["step"].as_u64() == Some(DEVICE_RECEIPT_STEP)
                && body["sent"].as_bool() == Some(true)
                && step["acknowledged"].as_bool() == Some(true),
            witness: step["witness"].as_str().map(Into::into),
        });
    }
    Some(Receipt::Single {
        step: usize::try_from(body["step"].as_u64()?).ok()?,
        sent: body["sent"].as_bool()?,
    })
}

fn read_onboarding_receipt(body: &Json) -> Option<Receipt> {
    Some(Receipt::Onboarding {
        task: match &body["task"] {
            Json::Null => None,
            id => Some(crate::baseline::onboarding::TaskId::parse(id.as_str()?).ok()?),
        },
        device: read_appliance_identity(&body["device"]),
        before: body["before"].as_str().map(str::to_owned),
        sent: body["sent"].as_bool()?,
    })
}

fn read_declaration_receipt(body: &Json) -> Option<Receipt> {
    let sent = body["sent"].as_bool();
    match body.get("replacement_device") {
        Some(identity) => Some(Receipt::DeclarationReplacement {
            device: (sent == Some(true))
                .then(|| read_appliance_identity(identity))
                .flatten(),
        }),
        None => Some(Receipt::Declaration { sent: sent? }),
    }
}

pub(crate) fn read_appliance_identity(body: &Json) -> Option<DeviceIdentity> {
    let member = body["member"].as_str()?;
    let version = body["version"].as_str()?;
    let build = body["build"].as_str()?;
    if [member, version, build].into_iter().any(str::is_empty) {
        return None;
    }
    Some(DeviceIdentity {
        member: member.to_owned(),
        version: version.to_owned(),
        build: build.to_owned(),
    })
}

/// The evidence of a readback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// The revision that the read saw.
    pub revision: Option<u64>,
    /// The digest of the object that the read saw, as
    /// [`baseline_digest`] gives it.
    pub digest: Option<String>,
    /// Fields of the unit that do not show the after-image.
    pub drift: Vec<String>,
    /// Secret fields that show clear text after the write: the device did
    /// not encrypt them.
    pub clear: Vec<String>,
    /// The audit of a recovery, with the three images of each field.
    pub audit: Option<crate::audit::Audit>,
}

/// The error of the exchange that commits. An HTTP 5xx reply is not proof
/// that the change was not applied, so the attempt is in doubt, and the fence
/// or the mark settles it.
pub(crate) fn commit_error(cause: Problem) -> Problem {
    let failed = matches!(cause.native.status, Some(500..=599));
    if failed && cause.delivery == bigip_call::Delivery::Answered {
        return cause.delivered(bigip_call::Delivery::MaybeDelivered);
    }
    cause
}

/// How long an attempt stays in doubt before the next check: the execution
/// limit of a path, after which no late commit of it can start.
pub const IN_DOUBT_CHECK: Duration = Duration::from_secs(30);

/// The time after the send of a commit when no transaction can still take
/// effect: the idle limit of 120 s and then the execution limit of 300 s.
pub(crate) const TRANSACTION_LIFE: Duration = Duration::from_secs(420);

/// Whether a request that was sent at this time can no longer take effect.
pub(crate) fn expired(at: Option<u64>) -> bool {
    at.is_some_and(|at| epoch_now() >= at.saturating_add(TRANSACTION_LIFE.as_secs()))
}

pub(crate) fn possibly_delivered() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.commit.unknown",
        "the commit was possibly delivered",
    )
    .delivered(bigip_call::Delivery::MaybeDelivered)
}

/// The wall-clock time in seconds since the epoch.
pub(crate) fn epoch_now() -> u64 {
    clock::since_epoch().as_secs()
}

/// The wall-clock time of the next check of an attempt in doubt. It is a
/// wall clock, so the journal keeps it.
#[must_use]
pub fn next_check() -> SystemTime {
    clock::wall_time() + IN_DOUBT_CHECK
}

/// A change of the instances of a workload engine: a classic iApp service, an
/// iApps LX block or an AS3 tenant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineInstance {
    /// The engine made this instance.
    Made(ObjectRef),
    /// The engine removed this instance.
    Removed(ObjectRef),
}

/// Why nothing took effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// No change was sent.
    NotSent,
    /// The attempt was revoked, so it cannot commit.
    Revoked,
    /// The baseline changed before the change was sent.
    Stale,
}

impl Proof {
    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotSent => "not-sent",
            Self::Revoked => "revoked",
            Self::Stale => "stale",
        }
    }
}

/// The result of a submission or a resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// An attempt of this run committed.
    Committed {
        /// The attempt that won the fence.
        attempt: String,
        /// The readback.
        readback: Evidence,
    },
    /// The desired state is there, but this run did not make it.
    Satisfied {
        /// The readback.
        readback: Evidence,
    },
    /// Nothing took effect.
    NotCommitted {
        /// Why nothing took effect.
        proof: Proof,
        /// The cause.
        cause: Problem,
    },
    /// The device examined the change and refused it.
    Refused {
        /// The step that the device refused, if it named one.
        step: Option<usize>,
        /// The native refusal.
        problem: Problem,
    },
    /// An attempt of a different run committed the fence.
    LostRace {
        /// The winning attempt.
        winner: String,
    },
    /// An effect was possibly applied.
    InDoubt {
        /// The receipt. A readback that failed after an answered commit has
        /// none.
        receipt: Option<Receipt>,
        /// When to check again.
        next_check: SystemTime,
        /// The last cause, for the error that the program gets.
        cause: Problem,
    },
}

/// Reads the conflict key again through `source`, and compares it with the
/// after-image of the unit. Any codec uses it after a commit.
#[must_use]
pub fn verify(source: &dyn Source, call: &Call, unit: &Unit, attempt: &str) -> Outcome {
    if !unit.joined.is_empty() {
        return verify_joined(source, call, unit, attempt);
    }
    verify_one(source, call, unit, attempt)
}

/// The readback of a switch of several units: each unit, with the drift of
/// all. The revision and digest are those of the first.
fn verify_joined(source: &dyn Source, call: &Call, unit: &Unit, attempt: &str) -> Outcome {
    let mut first = None;
    let (mut drift, mut clear) = (vec![], vec![]);
    for one in unit.each() {
        match verify_one(source, call, one, attempt) {
            Outcome::Committed { readback, .. } => {
                drift.extend(readback.drift.iter().cloned());
                clear.extend(readback.clear.iter().cloned());
                first.get_or_insert(readback);
            }
            other => return other,
        }
    }
    let mut readback = first.unwrap_or(Evidence {
        revision: None,
        digest: None,
        drift: vec![],
        clear: vec![],
        audit: None,
    });
    readback.drift = drift;
    readback.clear = clear;
    Outcome::Committed {
        attempt: attempt.into(),
        readback,
    }
}

fn verify_one(source: &dyn Source, call: &Call, unit: &Unit, attempt: &str) -> Outcome {
    // A unit with no after-image, such as an apply, has nothing to read
    // back here: its path gives the evidence.
    if unit.expect.is_empty() && unit.operations.is_empty() {
        return Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: None,
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: None,
            },
        };
    }
    let view = match crate::read_codec(call, "readback", source, &Read::keys([unit.key.clone()])) {
        Ok(view) => view,
        Err(cause) => {
            return Outcome::InDoubt {
                next_check: next_check(),
                receipt: None,
                cause,
            };
        }
    };
    let owner = view.observation(&unit.key);
    let clear = unit
        .expect
        .iter()
        .filter(|e| e.expected == Expected::Sealed && shows_clear(owner, e))
        .map(|e| format!("{}.{}", e.target, e.field.as_deref().unwrap_or_default()))
        .collect();
    let drift = unit
        .expect
        .iter()
        .filter(|e| !shows(owner, e) || unproven_absence(unit, owner, e))
        .map(|e| match &e.field {
            Some(field) => format!("{}.{field}", e.target),
            None => e.target.to_string(),
        })
        .collect();
    Outcome::Committed {
        attempt: attempt.into(),
        readback: Evidence {
            revision: owner.and_then(|o| o.provenance.revision),
            digest: owner.map(baseline_digest),
            drift,
            clear,
            audit: None,
        },
    }
}

/// Reads the baseline of each object of the unit one more time, right before
/// the commit. The fence stops only writers that use it.
///
/// # Errors
/// `stale` when an object is not as the unit read it, or the problem of the
/// read.
pub fn unchanged(source: &dyn Source, call: &Call, unit: &Unit) -> Result<(), Problem> {
    for one in unit.each().filter(|one| !one.operations.is_empty()) {
        let keys = std::iter::once(one.key.clone()).chain(
            one.additional_baseline
                .iter()
                .map(|before| before.key.clone()),
        );
        let view = crate::read_once(call, "commit", source, &Read::keys(keys))?;
        let changed = |key: &ObjectRef| {
            Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "another writer changed the object just before the commit",
            )
            .target(key.to_string())
        };
        if view
            .observation(&one.key)
            .is_none_or(|object| !is_baseline(object, one))
        {
            return Err(changed(&one.key));
        }
        if let Some(before) = &one.additional_baseline
            && view.observation(&before.key).is_none_or(|object| {
                let mut object = object.clone();
                object.provenance.revision = object.provenance.revision.or(before.revision);
                baseline_digest(&object) != before.digest
            })
        {
            return Err(changed(&before.key));
        }
    }
    Ok(())
}

/// True when the object is still the baseline of the unit, in the form of
/// digest that its codec uses.
fn is_baseline(object: &Observation, unit: &Unit) -> bool {
    let mut object = object.clone();
    // The last read of tmsh leaves out the epoch.
    object.provenance.revision = object.provenance.revision.or(unit.baseline);
    let operations: Vec<&Operation> = unit.operations.iter().collect();
    unit.baseline_digest == baseline_digest(&object)
        || unit.baseline_digest == crate::codec::rest::projection_digest(&object, &operations)
}

/// The places that the device gave to new entries in the order of a DNS pool
/// or name, where they are not the places that the units sent: it closes the
/// gap that a removed entry leaves (LAB-96). Read right after the commit. If
/// anything else of an object is not as its unit left it, another writer can
/// have moved the entries, so its places are not given.
///
/// Also each part that an object of the run has and that no unit made, such as
/// the profile that BIG-IP gives to a new virtual server, as present.
///
/// # Errors
/// The problem of a read.
pub fn placed(source: &dyn Source, call: &Call, units: &[Unit]) -> Result<Vec<Expect>, Problem> {
    let mut out = Vec::new();
    for key in made_whole(units).filter(|key| has_parts(&key.kind)) {
        let view = crate::read_once(call, "readback", source, &Read::keys([key.clone()]))?;
        out.extend(foreign(view.observation(key), units).map(|target| Expect {
            target,
            field: None,
            expected: Expected::Present,
        }));
    }
    for unit in units.iter().flat_map(Unit::each) {
        let created = || {
            unit.operations.iter().filter_map(|op| match &op.change {
                Change::Create(fields) => Some((op, fields)),
                _ => None,
            })
        };
        let place = |op: &Operation| bigip_planner::parts::order_field(&op.target.kind);
        if !created().any(|(op, _)| place(op).is_some()) {
            continue;
        }
        let view = crate::read_once(call, "readback", source, &Read::keys([unit.key.clone()]))?;
        let owner = view.observation(&unit.key);
        let mut moved = Vec::new();
        let mut same = unit.expect.iter().all(|e| shows(owner, e));
        for (op, fields) in created() {
            for (name, value) in fields {
                let sent = Expect {
                    target: op.target.clone(),
                    field: Some(name.clone()),
                    expected: Expected::Value(value.clone()),
                };
                if shows(owner, &sent) || unread(owner, &sent) {
                    continue;
                }
                let got = locate(owner, &op.target).map(|entry| entry.field(name));
                match got.as_ref().and_then(FieldState::value) {
                    Some(got @ Value::Integer(_)) if place(op) == Some(&**name) => {
                        moved.push(Expect {
                            expected: Expected::Value(got.clone()),
                            ..sent
                        });
                    }
                    _ => same = false,
                }
            }
        }
        if same {
            out.extend(moved);
        }
    }
    Ok(out)
}

/// The objects that the units created.
fn made_whole(units: &[Unit]) -> impl Iterator<Item = &ObjectRef> {
    let ops = units
        .iter()
        .flat_map(Unit::each)
        .flat_map(|unit| &unit.operations);
    ops.filter(|op| op.target.parent.is_none() && matches!(op.change, Change::Create(_)))
        .map(|op| &op.target)
}

/// Whether the library knows a kind of entry of this kind.
fn has_parts(kind: &bigip_object::Kind) -> bool {
    let owner = kind.path();
    crate::schema().kinds().any(|known| {
        let path = known.kind.path();
        path.rsplit_once('/')
            .is_some_and(|(prefix, _)| prefix == owner)
    })
}

/// The parts of the object that no unit made. A member that BIG-IP made from a
/// domain name is not one.
fn foreign(owner: Option<&Observation>, units: &[Unit]) -> impl Iterator<Item = ObjectRef> {
    let made = |key: &ObjectRef| {
        let mut ops = units
            .iter()
            .flat_map(Unit::each)
            .flat_map(|unit| &unit.operations);
        ops.any(|op| op.target == *key && matches!(op.change, Change::Create(_)))
    };
    owner
        .into_iter()
        .flat_map(|owner| owner.parts.values())
        .filter(move |part| !bigip_planner::parts::is_made(part) && !made(&part.key))
        .map(|part| part.key.clone())
}

/// The targets that `inverse` writes and that no longer show what the
/// committed `units` left there, in the order of the run. `placed` has the
/// places and the parts that [`placed`] gave after the commit. A part that came
/// later counts too when `inverse` deletes its object: nobody asked to remove it.
///
/// # Errors
/// The problem of a read.
pub fn overtaken(
    source: &dyn Source,
    call: &Call,
    units: &[Unit],
    placed: &[Expect],
    inverse: &[Unit],
) -> Result<Vec<String>, Problem> {
    let written: Vec<&Operation> = inverse
        .iter()
        .flat_map(Unit::each)
        .flat_map(|unit| &unit.operations)
        .collect();
    let covers = |e: &Expect| {
        written.iter().any(|op| {
            if op.field.is_none() {
                within(&e.target, &op.target)
            } else {
                op.target == e.target && (e.field.is_none() || op.field == e.field)
            }
        })
    };
    let mut left: Vec<(&ObjectRef, Expect)> = Vec::new();
    for unit in units.iter().flat_map(Unit::each) {
        for op in &unit.operations {
            let mut entries = vec![expect(op)];
            if let Change::Create(fields) = &op.change {
                entries.extend(fields.iter().map(|(name, value)| {
                    let given = placed
                        .iter()
                        .find(|e| e.target == op.target && e.field.as_ref() == Some(name));
                    given.cloned().unwrap_or_else(|| Expect {
                        target: op.target.clone(),
                        field: Some(name.clone()),
                        expected: Expected::Value(value.clone()),
                    })
                }));
            }
            for entry in entries {
                left.retain(|(_, e)| match &entry.field {
                    Some(field) => e.target != entry.target || e.field.as_ref() != Some(field),
                    None => !within(&e.target, &entry.target),
                });
                left.push((&unit.key, entry));
            }
        }
    }
    left.retain(|(_, entry)| covers(entry));
    let mut out = Vec::new();
    let goes = |key: &ObjectRef| {
        let mut ops = written.iter();
        ops.any(|op| op.target == *key && op.change == Change::Delete)
    };
    let created: std::collections::BTreeSet<&ObjectRef> =
        made_whole(units).filter(|key| goes(key)).collect();
    let keys: std::collections::BTreeSet<&ObjectRef> = left.iter().map(|(key, _)| *key).collect();
    for key in keys {
        let view = crate::read_once(call, "revert", source, &Read::keys([key.clone()]))?;
        let owner = view.observation(key);
        if created.contains(key) {
            let known = |part: &ObjectRef| {
                let mut parts = placed.iter().filter(|e| e.field.is_none());
                parts.any(|e| e.target == *part)
            };
            let later = foreign(owner, units).filter(|part| !known(part));
            out.extend(later.map(|part| part.to_string()));
        }
        out.extend(
            left.iter()
                .filter(|(k, e)| *k == key && !shows(owner, e) && !unread(owner, e))
                .map(|(_, e)| match &e.field {
                    Some(field) => format!("{}.{field}", e.target),
                    None => e.target.to_string(),
                }),
        );
    }
    Ok(out)
}

/// True for a target that is `object` or a part of it.
fn within(target: &ObjectRef, object: &ObjectRef) -> bool {
    std::iter::successors(Some(target), |key| key.parent.as_deref()).any(|key| key == object)
}

/// True for a field that the device never gives back, such as a secret.
fn unread(owner: Option<&Observation>, expect: &Expect) -> bool {
    expect.field.as_ref().is_some_and(|field| {
        locate(owner, &expect.target).is_some_and(|object| {
            matches!(
                object.field(field),
                FieldState::Opaque(_) | FieldState::Unread(_)
            )
        })
    })
}

/// True for an entry that must be absent when the device does not show the
/// object that had it, and the unit does not delete that object. An account
/// gets the same answer for an object outside its partitions (LAB-61).
fn unproven_absence(unit: &Unit, owner: Option<&Observation>, expect: &Expect) -> bool {
    let absent = |e: &Expect| e.field.is_none() && e.expected == Expected::Absent;
    let gone = owner.is_none_or(|o| o.presence != Presence::Present);
    gone && expect.target.parent.is_some()
        && absent(expect)
        && !unit
            .expect
            .iter()
            .any(|e| e.target == unit.key && absent(e))
}

/// True when a secret field of the after-image shows clear text.
fn shows_clear(owner: Option<&Observation>, expect: &Expect) -> bool {
    let object = locate(owner, &expect.target);
    let field = expect.field.as_deref().unwrap_or_default();
    if crate::keeps_clear(&expect.target.kind, field) {
        return false;
    }
    object.is_some_and(
        |o| matches!(o.field(field), FieldState::Opaque(text) if &*text == crate::CLEAR),
    )
}

/// The object or part that a target names, inside the observation of its
/// owner.
pub(crate) fn locate<'a>(
    owner: Option<&'a Observation>,
    target: &ObjectRef,
) -> Option<&'a Observation> {
    let mut chain = vec![target];
    while let Some(parent) = chain.last().and_then(|k| k.parent.as_deref()) {
        chain.push(parent);
    }
    chain.pop();
    let mut object = owner;
    for key in chain.iter().rev() {
        object = object.and_then(|o| {
            o.parts
                .get(key.name.as_deref().unwrap_or_default())
                .filter(|part| part.key.kind == key.kind)
                .or_else(|| o.parts.values().find(|part| part.key == **key))
                .or_else(|| o.blocks.values().flatten().find(|one| one.key == **key))
        });
    }
    object
}

/// True for the state that a clear of the field leaves on a device that gives
/// the default as an ordinary value.
fn is_default(kind: &Kind, name: &str, state: &FieldState) -> bool {
    crate::schema()
        .get(kind)
        .and_then(|known| known.get(name))
        .is_some_and(|field| bigip_planner::rule_text::is_cleared(field, state))
}

/// True when the observation of the owner shows one entry of the after-image.
pub(crate) fn shows(owner: Option<&Observation>, expect: &Expect) -> bool {
    let object = locate(owner, &expect.target);
    let present = object.is_some_and(|o| o.presence == Presence::Present);
    let Some(field) = &expect.field else {
        return match expect.expected {
            Expected::Absent => {
                let hidden = |o: &Observation| matches!(o.presence, Presence::Unknown(_));
                !present && !owner.is_some_and(hidden) && !object.is_some_and(hidden)
            }
            _ => present,
        };
    };
    let Some(object) = object.filter(|_| present) else {
        return false;
    };
    let state = object.field(field);
    match &expect.expected {
        Expected::Value(value) => match (state.value(), value) {
            _ if bigip_planner::rule_text::shows(&expect.target.kind, field, &state, value) => true,
            // A script body compares after the change that the device makes.
            (Some(Value::Text(got)), Value::Text(want))
                if field.as_ref() == crate::CODE
                    || crate::content::content().form(&expect.target.kind.path(), field)
                        == crate::content::ContentForm::Script =>
            {
                let script = crate::content::Normalise::Script;
                crate::content::normalise(script, got) == crate::content::normalise(script, want)
            }
            (got, want) => got == Some(want),
        },
        Expected::Null => state == FieldState::ExplicitNull,
        Expected::Default => match &state {
            FieldState::Unset
            | FieldState::Known {
                origin: Origin::Default { .. },
                ..
            } => true,
            _ => is_default(&expect.target.kind, field, &state),
        },
        // A field that the device does not show is not shown in the
        // readback either; clear text is not a sealed secret.
        Expected::Sealed => match &state {
            FieldState::Opaque(text) if &**text == crate::CLEAR => {
                crate::keeps_clear(&expect.target.kind, field)
            }
            FieldState::Opaque(_) => crate::is_encrypted(&state),
            FieldState::Unset | FieldState::Unread(_) => true,
            _ => false,
        },
        Expected::Present | Expected::Absent => false,
    }
}

/// The after-image entry of one operation.
#[must_use]
pub fn expect(op: &Operation) -> Expect {
    let (field, expected) = match &op.change {
        Change::Set(value) => (op.field.clone(), Expected::Value(value.clone())),
        Change::Null => (op.field.clone(), Expected::Null),
        Change::Clear => (op.field.clone(), Expected::Default),
        Change::Create(_) => (None, Expected::Present),
        Change::Delete => (None, Expected::Absent),
        // Only an inverse is irreversible, and a revert refuses it first.
        Change::Secret(_) | Change::Irreversible => (op.field.clone(), Expected::Sealed),
    };
    Expect {
        target: op.target.clone(),
        field,
        expected,
    }
}

/// The name of the capability operation of a semantic operation.
#[must_use]
pub fn operation_name(op: &Operation) -> &'static str {
    if crate::codec::blocks::is_member(op) {
        return match &op.change {
            Change::Set(_) => "set-block-field",
            Change::Clear => "clear-block-field",
            Change::Null => "null-block-field",
            Change::Secret(_) => "set-block-secret",
            Change::Create(_) | Change::Delete | Change::Irreversible => "irreversible",
        };
    }
    let part = op.target.parent.is_some();
    match (&op.change, part) {
        (Change::Create(_), false) => "create",
        (Change::Delete, false) => "delete",
        (Change::Create(_), true) => "add-part",
        (Change::Delete, true) => "remove-part",
        (Change::Set(_), false) => "set-field",
        (Change::Clear, false) => "clear-field",
        (Change::Null, false) => "null-field",
        (Change::Set(_), true) => "set-member-field",
        (Change::Clear, true) => "clear-member-field",
        (Change::Null, true) => "null-member-field",
        (Change::Secret(_), false) => "set-secret",
        (Change::Secret(_), true) => "set-member-secret",
        (Change::Irreversible, _) => "irreversible",
    }
}

/// Records a receipt before the next native step. Execution implements it
/// with its durable store.
pub trait Recorder {
    /// Records the receipt of the attempt.
    ///
    /// # Errors
    /// The problem of the store. The codec sends nothing more after it.
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem>;
}

/// The writes of one device, through the codecs. Execution calls it for each
/// attempt, and never names a driver.
pub trait Transactions: Send + Sync {
    /// Divides a change set into units. Pure.
    ///
    /// # Errors
    /// `invalid` or `unsupported` for a change that no route can carry.
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem>;

    /// The units of a change set in the order of their run, with the steps
    /// of each apply cycle: the publish of a draft, the apply of a policy
    /// and the copy that a switch attaches. Pure.
    ///
    /// # Errors
    /// As [`Self::units`], or the problem of a cycle.
    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &crate::cycle::Choices,
    ) -> Result<Vec<Unit>, Problem> {
        let units = self.units(change)?;
        crate::cycle::arrange_with(baselines, units, self.tmsh(), choices)
    }

    /// True when this codec sends the unit: its route and the form of its
    /// steps are of this codec. A device with more than one driver gives
    /// each unit to the first codec that sends it.
    fn owns(&self, _unit: &Unit) -> bool {
        true
    }

    /// The driver that sends the unit, for a codec of more than one driver.
    /// `None` for a codec of one driver.
    fn driver_name(&self, _unit: &Unit) -> Option<String> {
        None
    }

    /// The names of the drivers that it sends through, in order. Empty for a
    /// codec, which has no name of its own.
    fn drivers(&self) -> Vec<String> {
        vec![]
    }

    /// True if it reaches the services of iControl REST, such as iApps LX.
    fn engines(&self) -> bool {
        false
    }

    /// True if it can send tmsh commands, also through one driver of a list.
    fn shell(&self) -> bool {
        self.tmsh()
    }

    /// True when the units of this codec go in a tmsh `cli transaction`.
    fn tmsh(&self) -> bool {
        false
    }

    /// Whether this route can carry a secret: its transport verifies the
    /// device, and its driver has a resolver. Qualify asks this before any
    /// send. No I/O.
    ///
    /// # Errors
    /// `bigip.secret.not-allowed` or `bigip.secret.no-resolver`.
    fn carries_secrets(&self) -> Result<(), Problem> {
        Err(bigip_call::secret::problem(
            "not_allowed",
            "this route does not carry a secret",
        ))
    }

    /// Changes a lock in one native transaction: the forms of
    /// [`crate::lock`], encoded for the driver. `expiry` is in seconds since
    /// 1970.
    ///
    /// # Errors
    /// `unsupported` for a route without locks. `conflict` with code
    /// `bigip.lock.held` or `bigip.lock.lost` when the device refused the
    /// change; nothing changed. A problem with the delivery
    /// `maybe-delivered` leaves the result unknown: [`Self::holds`] tells.
    fn lock(
        &self,
        _call: &Call,
        _op: crate::lock::LockOp<'_>,
        _key: &ObjectRef,
        _token: &str,
        _expiry: u64,
    ) -> Result<(), Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.lock.unsupported",
            "this route has no locks",
        ))
    }

    /// Renews a lock that this token holds.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn renew(&self, call: &Call, key: &ObjectRef, token: &str, expiry: u64) -> Result<(), Problem> {
        self.lock(call, crate::lock::LockOp::Renew, key, token, expiry)
    }

    /// Takes an expired lock from the token `old`.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn steal(
        &self,
        call: &Call,
        key: &ObjectRef,
        old: &str,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.lock(call, crate::lock::LockOp::Steal { old }, key, token, expiry)
    }

    /// Gives up a lock, only with the token of this acquisition.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn unlock(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<(), Problem> {
        self.lock(call, crate::lock::LockOp::Release, key, token, 0)
    }

    /// Whether the `held` group of this acquisition is there. A missing one
    /// is not proof of a steal: a cleanup or a restore also removes it.
    ///
    /// # Errors
    /// As [`Self::lock`], or the problem of the read.
    fn holds(&self, _call: &Call, _key: &ObjectRef, _token: &str) -> Result<bool, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.lock.unsupported",
            "this route has no locks",
        ))
    }

    /// Who holds the lock of a key. `None` when the lock is free, or when its
    /// group does not have the records of a lock.
    ///
    /// # Errors
    /// As [`Self::lock`], or the problem of the read.
    fn holder(
        &self,
        _call: &Call,
        _key: &ObjectRef,
    ) -> Result<Option<crate::lock::Holder>, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.lock.unsupported",
            "this route has no locks",
        ))
    }

    /// The steps of [`Self::release_steps`], in the form of the codec that
    /// sends `unit`.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn release_steps_for(
        &self,
        _unit: &Unit,
        held: &[(ObjectRef, String)],
    ) -> Result<Vec<Step>, Problem> {
        self.release_steps(held)
    }

    /// Whether the codec that sends `unit` can carry a secret. No I/O.
    ///
    /// # Errors
    /// As [`Self::carries_secrets`].
    fn carries_secrets_for(&self, _unit: &Unit) -> Result<(), Problem> {
        self.carries_secrets()
    }

    /// The native steps that give up each lock in a switch. The switch
    /// puts them before its fence, so a switch whose token is gone fails as
    /// a whole.
    ///
    /// # Errors
    /// As [`Self::lock`].
    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        if held.is_empty() {
            return Ok(Vec::new());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.lock.unsupported",
            "this route has no locks",
        ))
    }

    /// Compares a request for an AS3 tenant with the device. AS3 keeps a record of
    /// each comparison, so this is not only a read.
    ///
    /// # Errors
    /// `unsupported` for a route that does not reach AS3, or the refusal of AS3.
    fn compare_tenant(
        &self,
        _call: &Call,
        _key: &ObjectRef,
        _action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.preview.opaque",
            "no driver of this device reaches AS3",
        ))
    }

    /// Renders a template of FAST. The device makes no application, and the
    /// request has no secret.
    ///
    /// # Errors
    /// `unsupported` for a route that does not reach FAST, or the refusal of FAST.
    #[cfg(feature = "document-types")]
    fn render_fast(
        &self,
        _call: &Call,
        _request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.fast.unsupported",
            "no driver of this device reaches FAST",
        ))
    }

    /// Stages content by digest. Idempotent.
    ///
    /// # Errors
    /// The problem of the driver.
    fn stage(&self, _call: &Call, _unit: &Unit) -> Result<(), Problem> {
        Ok(())
    }

    /// Validates and commits the unit one time. It records each receipt
    /// before the next step. A unit with a [guard](Unit::guard) goes only
    /// in a native transaction of the configuration database.
    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome;

    /// Removes the temporary files that an attempt with this outcome left on the
    /// device. It gives the receipt with what it did, or `None` if there is
    /// nothing to do. It never changes the outcome.
    fn tidy(
        &self,
        _call: &Call,
        _unit: &Unit,
        _attempt: &str,
        _receipt: &Receipt,
        _outcome: &Outcome,
    ) -> Option<Receipt> {
        None
    }

    /// Finds the outcome of an attempt. It never sends a change.
    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome;

    /// Makes sure that the old attempt cannot commit.
    ///
    /// # Errors
    /// The problem of the driver.
    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem>;

    /// Removes the fence and the staged content.
    ///
    /// # Errors
    /// The problem of the driver.
    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem>;

    /// Removes what a unit of the prepare staged, after its run stopped
    /// before the switch: a copy that no record of generations names, or a
    /// draft that the plan made. No traffic uses them before the switch.
    /// What is gone is removed.
    ///
    /// # Errors
    /// The problem of the driver.
    fn unstage(&self, _call: &Call, _unit: &Unit) -> Result<(), Problem> {
        Ok(())
    }

    /// The epoch of a key: a digest of the names of its fences, which every
    /// driver of the device can read. Each commit adds a fence, so the
    /// epoch moves with each fenced write.
    ///
    /// # Errors
    /// The problem of the driver.
    fn fence_epoch(&self, _call: &Call, _key: &ObjectRef) -> Result<Option<u64>, Problem> {
        Ok(None)
    }
}

/// True when a virtual transaction puts the unit in its switch: a unit of
/// the configuration database, or the publish of a draft. A unit of an
/// apply cycle goes before the switch.
#[must_use]
pub fn in_switch(unit: &Unit) -> bool {
    crate::cycle::cycle_of(&unit.key.kind).is_none()
        || unit.needs.iter().any(|n| n.operation == "publish")
}

/// The digest of the facts of a whole scope, as every source reads them:
/// the presence, each field that a schema describes, and each part. It
/// leaves out the revision and the origin of a value, which differ between
/// sources, and a field whose write is not proven, which some sources leave out.
#[must_use]
pub fn scope_digest(object: Option<&Observation>) -> String {
    fn feed(hash: &mut Sha256, object: &Observation) {
        hash.update(object.key.to_string());
        hash.update(format!("|{:?}|", object.presence));
        let known = crate::schema().get(&object.key.kind);
        let is_unproven = |name: &str| {
            let field = known.and_then(|known| known.get(name));
            field.is_some_and(|field| field.unproven_write)
        };
        for (name, state) in object.fields.iter().filter(|(name, _)| !is_unproven(name)) {
            let text = match state {
                FieldState::Known { value, .. } => format!("={value}"),
                FieldState::ExplicitNull => "null".into(),
                FieldState::Unset => "unset".into(),
                FieldState::Unread(_) => "unread".into(),
                // The native form of one source: never a shared fact.
                FieldState::Opaque(_) => continue,
            };
            hash.update(format!("{name}{text}\n"));
        }
        for part in object.parts.values().filter(|p| !is_in_text(&p.key.kind)) {
            feed(hash, part);
        }
    }
    let mut hash = Sha256::new();
    match object {
        Some(object) => feed(&mut hash, object),
        None => hash.update("absent"),
    }
    hex::encode(hash.finalize())
}

/// The fence of a key from the facts of its scope and its epoch: every
/// driver and agent with the same baseline derives the same name.
#[must_use]
pub fn scope_fence(key: &ObjectRef, object: Option<&Observation>, epoch: u64) -> String {
    fence_name(key, &format!("{}|{epoch}", scope_digest(object)))
}

/// The fence of a later unit of the same key in one plan, such as the
/// publish after the draft of an LTM policy: the position of the unit among
/// the units of its key keeps each fence its own, and every driver with the
/// same plan derives the same names.
#[must_use]
pub fn scope_fence_at(
    key: &ObjectRef,
    object: Option<&Observation>,
    epoch: u64,
    position: usize,
) -> String {
    if position == 0 {
        return scope_fence(key, object, epoch);
    }
    fence_name(key, &format!("{}|{epoch}|{position}", scope_digest(object)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REST gives the delay of a member, and the text of tmsh can leave it out.
    #[test]
    fn the_fence_has_no_field_that_only_some_sources_give() {
        let provenance = bigip_object::Provenance {
            source: "rest".into(),
            revision: None,
            complete: true,
        };
        let key = ObjectRef::new("ltm/pool", "/P/web").part("ltm/pool/members", "/P/web1:80");
        let mut member = Observation::present("a", key.clone(), provenance);
        let set = |member: &mut Observation, field: &str, value: i64| {
            let value = FieldState::explicit(bigip_object::Value::Integer(value));
            member.fields.insert(field.into(), value);
        };
        set(&mut member, "ratio", 1);
        let by_text = scope_fence(&key, Some(&member), 1);
        set(&mut member, "delay-timeout", 0);
        assert_eq!(by_text, scope_fence(&key, Some(&member), 1));
        set(&mut member, "ratio", 2);
        assert_ne!(by_text, scope_fence(&key, Some(&member), 1));
    }

    /// The name of a community is a secret that BIG-IP keeps in clear text. A
    /// password in clear text is still a fault.
    #[test]
    fn a_community_name_in_clear_text_is_as_expected() {
        for (list, field, expected) in [
            ("communities", "community-name", true),
            ("traps", "community", true),
            ("traps", "auth-password", false),
            ("users", "auth-password", false),
        ] {
            let owner = ObjectRef::new("sys/snmp", "");
            let target = owner
                .clone()
                .part(&*format!("sys/snmp/{list}"), "/Common/one");
            let provenance = bigip_object::Provenance {
                source: "rest".into(),
                revision: None,
                complete: true,
            };
            let mut entry = Observation::present("a", target.clone(), provenance.clone());
            let clear = FieldState::Opaque(crate::CLEAR.into());
            entry.fields.insert(field.into(), clear);
            let mut seen = Observation::present("a", owner, provenance);
            seen.parts.insert("/Common/one".into(), entry);
            let expect = Expect {
                target,
                field: Some(field.into()),
                expected: Expected::Sealed,
            };
            assert_eq!(super::shows(Some(&seen), &expect), expected, "{list}");
            assert_ne!(super::shows_clear(Some(&seen), &expect), expected, "{list}");
        }
    }

    #[test]
    fn the_result_of_a_monitor_is_no_part_of_the_baseline() {
        let digest = |kind: &str, field: &str, value: &str| {
            let provenance = bigip_object::Provenance {
                source: "tmsh".into(),
                revision: None,
                complete: true,
            };
            let pool = ObjectRef::new("ltm/pool", "/P/web");
            let mut owner = Observation::present("a", pool.clone(), provenance.clone());
            let mut part = Observation::present("a", pool.part(kind, "/P/web1:80"), provenance);
            part.fields
                .insert(field.into(), FieldState::Opaque(value.into()));
            owner.parts.insert("/P/web1:80".into(), part);
            baseline_digest(&owner)
        };
        let state = |value: &str| digest("ltm/pool/members", "state", value);
        for value in ["down", "checking", "unchecked"] {
            assert_eq!(state("up"), state(value), "{value}");
        }
        assert_ne!(state("up"), state("user-down"));
        let limit = |value: &str| digest("ltm/pool/members", "rate-limit", value);
        assert_ne!(limit("disabled"), limit("100"));
        let other = |value: &str| digest("gtm/pool/a/members", "state", value);
        assert_ne!(other("up"), other("down"));
    }

    #[test]
    fn a_fence_is_a_data_group_a_record_or_none() {
        let mut unit = Unit {
            key: ObjectRef::new("ltm/pool", "/P/checkout"),
            route: "r".into(),
            driver: None,
            guarantee: Guarantee::AtomicFenced,
            baseline: None,
            baseline_digest: String::new(),
            additional_baseline: None,
            fence: "bigip_fence_a_b".into(),
            guard: vec![],
            joined: vec![],
            steps: vec![],
            footprint: vec![],
            expect: vec![],
            needs: vec![],
            operations: vec![],
        };
        assert_eq!(unit.fence_form(), Fence::Group("bigip_fence_a_b"));
        unit.fence = format!("{FENCE_GROUP}/bigip_fence_a_b");
        assert_eq!(
            unit.fence_form(),
            Fence::Record {
                group: FENCE_GROUP,
                record: "bigip_fence_a_b"
            }
        );
        assert_eq!(unit.fence_form().id(), "bigip_fence_a_b");
        unit.fence.clear();
        assert_eq!(unit.fence_form(), Fence::None);
        let data = fence_record_data("race a.1", "run {9}");
        assert!(data.chars().all(|c| c.is_ascii_hexdigit() || c == '.'));
        assert_eq!(
            read_fence_record_data(&data),
            Some(("race a.1".into(), "run {9}".into()))
        );
        assert_eq!(read_fence_record_data("x"), None);
    }

    #[test]
    fn a_secret_step_keeps_the_token_in_each_form() {
        let step = Step::TmshSecret {
            command: "modify ltm monitor http /P/probe".into(),
            settings: String::new(),
            option: "password".into(),
            token: bigip_call::secret::SecretToken::new("probe-v1").unwrap(),
        };
        assert_eq!(Step::from_json(&step.to_json()), Some(step.clone()));
        assert_eq!(
            step.native(),
            "modify ltm monitor http /P/probe { password <secret probe-v1> }"
        );
        let of_entry = Step::TmshSecret {
            command: "modify ltm profile client-ssl /P/x cert-key-chain modify { rsa {".into(),
            settings: String::new(),
            option: "passphrase".into(),
            token: bigip_call::secret::SecretToken::new("probe-v1").unwrap(),
        };
        assert_eq!(Step::from_json(&of_entry.to_json()), Some(of_entry.clone()));
        assert!(
            of_entry
                .native()
                .ends_with("{ rsa { passphrase <secret probe-v1> } }")
        );
        let new_entry = Step::TmshSecret {
            command: "modify sys snmp communities add { /Common/x {".into(),
            settings: "source 192.0.2.9".into(),
            option: "community-name".into(),
            token: bigip_call::secret::SecretToken::new("probe-v1").unwrap(),
        };
        assert_eq!(
            new_entry.native(),
            "modify sys snmp communities add { /Common/x { source 192.0.2.9 community-name \
             <secret probe-v1> } }"
        );
        let new = Step::TmshSecret {
            command: "create ltm auth radius-server /P/x".into(),
            settings: "server 192.0.2.9".into(),
            option: "secret".into(),
            token: bigip_call::secret::SecretToken::new("probe-v1").unwrap(),
        };
        assert_eq!(Step::from_json(&new.to_json()), Some(new.clone()));
        assert!(
            new.native()
                .ends_with("/P/x { server 192.0.2.9 secret <secret probe-v1> }")
        );
        assert!(step.is_tmsh());
    }

    #[test]
    fn each_receipt_keeps_its_stored_form() {
        let pool = ObjectRef::new("ltm/pool", "/P/checkout");
        let receipts = [
            Receipt::Rest {
                transaction: 7,
                queue: vec![
                    QueueReceipt {
                        step: 0,
                        order: Some(1),
                    },
                    QueueReceipt {
                        step: 1,
                        order: None,
                    },
                ],
                commit_sent: true,
                at: Some(1_797_636_635),
            },
            Receipt::Tmsh { submit_sent: false },
            Receipt::Declaration { sent: true },
            Receipt::DeclarationReplacement {
                device: Some(DeviceIdentity {
                    member: "local".into(),
                    version: "21.1.0.4".into(),
                    build: "0.0.3".into(),
                }),
            },
            Receipt::DeclarationReplacement { device: None },
            Receipt::DeclarationRetirement {
                device: DeviceIdentity {
                    member: "local".into(),
                    version: "21.1.0.4".into(),
                    build: "0.0.3".into(),
                },
            },
            Receipt::WafBulk {
                task: "a1".into(),
                sent: true,
            },
            Receipt::Apply {
                owner: ObjectRef::new("apm/profile/access", "/P/portal"),
                task: None,
                active_before: Some(4),
                sent: true,
                at: None,
            },
            Receipt::Merge {
                objects: vec![pool],
                sent: false,
            },
            Receipt::Single {
                step: 2,
                sent: true,
            },
            Receipt::Form {
                at: 1_797_636_635,
                sent: true,
            },
        ];
        for receipt in receipts {
            assert_eq!(
                Receipt::from_json(&receipt.to_json()),
                Some(receipt.clone())
            );
        }
        // A receipt that an older journal stored has no queue and no time.
        let old = json!({"rest": {"transaction": 3, "commit_sent": false}});
        assert!(matches!(
            Receipt::from_json(&old),
            Some(Receipt::Rest { transaction: 3, ref queue, commit_sent: false, at: None }) if queue.is_empty()
        ));
        assert!(Receipt::from_json(&json!({"unknown": {}})).is_none());
    }

    #[test]
    fn a_hidden_object_does_not_prove_that_its_entry_is_absent() {
        let pool = ObjectRef::new("ltm/pool", "/P/checkout");
        let delete = |target: ObjectRef| {
            expect(&Operation {
                target,
                field: None,
                change: Change::Delete,
                inverse: Change::Irreversible,
            })
        };
        let entry = delete(pool.clone().part("ltm/pool/members", "/P/web1:8443"));
        let unit = |expect| Unit {
            key: pool.clone(),
            route: "r".into(),
            driver: None,
            guarantee: Guarantee::AtomicFenced,
            baseline: None,
            baseline_digest: "d".into(),
            additional_baseline: None,
            fence: "f".into(),
            guard: vec![],
            joined: vec![],
            steps: vec![],
            footprint: vec![],
            expect,
            needs: vec![],
            operations: vec![],
        };
        let one = unit(vec![entry.clone()]);
        assert!(unproven_absence(&one, None, &entry));
        let provenance = bigip_object::Provenance {
            source: "fixture".into(),
            revision: None,
            complete: true,
        };
        let shown = Observation::present("east-a", pool.clone(), provenance);
        assert!(!unproven_absence(&one, Some(&shown), &entry));
        let all = unit(vec![delete(pool.clone()), entry.clone()]);
        assert!(!unproven_absence(&all, None, &entry));
    }

    #[test]
    fn a_unit_keeps_every_value_in_its_stored_form() {
        let pool = ObjectRef::new("ltm/pool", "/P/checkout");
        let member = pool.clone().part("ltm/pool/members", "/P/web1:8443");
        let op = Operation {
            target: member,
            field: Some("ratio".into()),
            change: Change::Set(Value::Integer(5)),
            inverse: Change::Clear,
        };
        let create = Operation {
            target: ObjectRef::new("ltm/virtual", "/P/vs"),
            field: None,
            change: Change::Create(BTreeMap::from([(
                "destination".into(),
                Value::Endpoint("/P/192.0.2.1:443".parse().unwrap()),
            )])),
            inverse: Change::Delete,
        };
        let unit = Unit {
            key: pool.clone(),
            route: "rest-transaction".into(),
            driver: None,
            guarantee: Guarantee::AtomicFenced,
            baseline: Some(7),
            baseline_digest: "d".into(),
            additional_baseline: None,
            fence: fence_name(&pool, "d"),
            guard: vec![],
            joined: vec![],
            steps: vec![Step::Tmsh {
                command: "modify ltm pool /P/checkout".into(),
            }],
            footprint: vec!["/P/checkout.members./P/web1:8443".into()],
            expect: vec![expect(&op), expect(&create)],
            needs: vec![Need {
                kind: "ltm/pool".into(),
                operation: operation_name(&op).into(),
                route: "r".into(),
            }],
            operations: vec![op, create],
        };
        assert_eq!(Unit::from_json(&unit.to_json()).unwrap(), unit);
        assert_eq!(unit.inverse()[0].change, Change::Delete);
    }
}
