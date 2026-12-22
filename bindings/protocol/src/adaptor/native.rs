// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use bigip_control::{
    ObjectId, Problem, Read, Report,
    blocking::Providers,
    estate::{
        Authority, Backend, BackendError, DeployError, Manifest, ObservationSource, Plan, PlanStep,
        ReaderPreview, VirtualTransaction,
        fixture::FixtureCheckpoint,
        lifecycle::{CheckedChange, Observation, WriteResult},
    },
};
use bigip_object::{Kind, View};

use crate::{
    Code, Failure,
    adaptor::{
        observation::Observer,
        session::Session,
        settings::ConnectionSettings,
        source::{Source, rest_read_failure},
    },
    deployment_check, refused_input,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObserveInput {
    id: ObjectId,
    fields: Vec<String>,
    writer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectedPreview {
    manifest: Manifest,
    drivers: BTreeMap<String, ConnectionSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewInput {
    authority: String,
    kind: String,
    #[serde(default)]
    follow: Vec<String>,
    #[serde(default)]
    whole: bool,
}

pub(crate) fn object_view(input: Value, source: impl Source) -> Result<View, Failure> {
    let input: ViewInput = serde_json::from_value(input)?;
    let read = Read {
        kind: Some(Kind::new(&input.kind)),
        follow: input.follow,
        whole: input.whole,
        ..Read::default()
    };
    source.load(&input.authority, &read)
}

pub(crate) fn observe(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: ObserveInput = serde_json::from_value(input)?;
    let session = source.observer().map_err(rest_read_failure)?;
    let projection = Value::Object(
        input
            .fields
            .into_iter()
            .map(|field| (field, Value::Null))
            .collect(),
    );
    let observation = session
        .observe(input.writer.as_deref(), &input.id, &projection)
        .map_err(rest_read_failure)?;
    Ok(json!({"writer": session.writer(), "observation": observation}))
}

pub(crate) fn preview(input: Value) -> Result<Value, Failure> {
    preview_with_drivers(input, BTreeMap::new(), &Providers::in_memory())
}

pub(crate) fn preview_with_drivers(
    input: Value,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<Value, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input)?;
    let preview = preview_estate_of(manifest, drivers, native_drivers, providers)?;
    Ok(serde_json::to_value(preview)?)
}

/// Compares a manifest with the devices and archives of its authorities.
///
/// # Errors
/// The manifest or the set of drivers is not valid. A read that fails is a diagnostic.
pub fn preview_estate(
    manifest: Manifest,
    drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<ReaderPreview, Failure> {
    preview_estate_of(manifest, BTreeMap::new(), drivers, providers)
}

fn preview_estate_of(
    manifest: Manifest,
    drivers: BTreeMap<String, ConnectionSettings>,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<ReaderPreview, Failure> {
    let ConnectedEstate { plan, sessions } =
        connect_estate(manifest, drivers, native_drivers, providers)?;
    let readers = sessions
        .iter()
        .map(|(id, reader)| (id.as_str(), reader as &dyn ObservationSource))
        .collect();
    plan.preview_readers(&readers).map_err(refused_input)
}

struct ConnectedEstate {
    plan: Plan,
    sessions: BTreeMap<String, Reader>,
}

/// A driver that cannot connect fails the reads of its own authority, and the
/// other authorities stay readable.
struct Reader(Result<Observer, Problem>);

impl ObservationSource for Reader {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem> {
        let session = self.0.as_ref().map_err(Clone::clone)?;
        session.observe(Some(writer), id, projection)
    }
}

fn connect_estate(
    manifest: Manifest,
    drivers: BTreeMap<String, ConnectionSettings>,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<ConnectedEstate, Failure> {
    // Refuse an unknown authority before any session connects to a device.
    if let Some(id) = drivers
        .keys()
        .chain(native_drivers.keys())
        .find(|id| !manifest.authorities.contains_key(*id))
    {
        return Err(Failure::invalid(format!("unknown authority {id}")));
    }
    if native_drivers.keys().any(|id| drivers.contains_key(id)) {
        return Err(Failure::invalid("an authority has more than one driver"));
    }
    let plan = Plan::build(manifest).map_err(refused_input)?;
    let sessions = drivers
        .into_iter()
        .map(|(id, driver)| (id, Reader(driver.observer())))
        .chain(native_drivers.into_iter().map(|(id, driver)| {
            let session = match driver {
                crate::ConnectedDriver::Archive(driver) => driver
                    .archive_codec(providers)
                    .and_then(|codec| Observer::archive(&codec)),
                crate::ConnectedDriver::Rest(connection) => {
                    providers.configure_connection(&connection);
                    Observer::rest(connection)
                }
                crate::ConnectedDriver::Tmsh(connection) => {
                    Session::open_tmsh(&connection, Some(providers))
                        .map(Observer::Tmsh)
                        .map_err(Problem::from)
                }
            };
            (id, Reader(session))
        }))
        .collect();
    Ok(ConnectedEstate { plan, sessions })
}

const LIVE_WRITE_BLOCKER: &str =
    "no qualified estate mutation and inverse are available on this transport";

struct ConnectedBackend<'a> {
    sessions: &'a BTreeMap<String, Reader>,
    desired: BTreeMap<&'a ObjectId, &'a Value>,
}

impl Backend for ConnectedBackend<'_> {
    fn observe(
        &mut self,
        authority: &Authority,
        object: &ObjectId,
    ) -> Result<Observation, BackendError> {
        let Reader(session) = self
            .sessions
            .get(&object.authority)
            .ok_or("no driver for this authority")?;
        let session = session.as_ref().map_err(Clone::clone)?;
        if session.writer() != Some(authority.writer.as_str()) {
            return Err("deployment requires a live connection to the designated writer".into());
        }
        Ok(session.observe(Some(&authority.writer), object, self.desired[object])?)
    }

    fn qualify(&mut self, _: &Authority, _: CheckedChange<'_>) -> Result<(), BackendError> {
        Err(LIVE_WRITE_BLOCKER.into())
    }

    fn write(&mut self, _: &Authority, _: CheckedChange<'_>) -> WriteResult {
        WriteResult::Refused(LIVE_WRITE_BLOCKER.into())
    }

    fn verify(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        Err("serving readiness and writer convergence are unqualified".into())
    }

    fn verify_restored(
        &mut self,
        authority: &Authority,
        step: &PlanStep,
        _: &Observation,
    ) -> Result<(), BackendError> {
        self.verify(authority, step)
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        Err("traffic drain is unqualified".into())
    }
}

fn deployment_blockers(
    input: Value,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<Vec<DeployError>, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input)?;
    let publication = manifest.publication.clone();
    let ConnectedEstate { plan, sessions, .. } =
        connect_estate(manifest, drivers, native_drivers, providers)?;
    let desired = plan
        .steps()
        .iter()
        .map(|step| (&step.object.id, &step.object.desired))
        .collect();
    let mut backend = ConnectedBackend {
        sessions: &sessions,
        desired,
    };
    let mut store = FixtureCheckpoint::default();
    let mut blockers = VirtualTransaction::new(&plan, &mut backend, &mut store)
        .check()
        .err()
        .unwrap_or_default();
    blockers.push(DeployError::Blocked {
        object: Box::new(publication),
        reason: LIVE_WRITE_BLOCKER.into(),
    });
    Ok(blockers)
}

pub(crate) fn check_deployment(input: Value) -> Result<Value, Failure> {
    check_with_drivers(input, BTreeMap::new(), &Providers::in_memory())
}

pub(crate) fn deploy(input: Value) -> Result<Value, Failure> {
    deploy_with_drivers(input, BTreeMap::new(), &Providers::in_memory())
}

pub(crate) fn check_with_drivers(
    input: Value,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<Value, Failure> {
    deployment_blockers(input, native_drivers, providers).map(deployment_check)
}

pub(crate) fn deploy_with_drivers(
    input: Value,
    native_drivers: BTreeMap<String, crate::ConnectedDriver>,
    providers: &Providers,
) -> Result<Value, Failure> {
    let blockers = deployment_blockers(input, native_drivers, providers)?;
    let lines: Vec<_> = blockers
        .iter()
        .map(|blocker| Report::new(blocker).to_string())
        .collect();
    Err(Failure::new(Code::DeploymentBlocked, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoke_value;

    #[test]
    fn timing_requires_direct_rest_and_a_qualified_rule() {
        let driver = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
        });
        let sample = |driver: &Value, rule: &str| {
            let input = json!({"driver": driver, "rule": rule});
            invoke_value("profile_timing_sample", input).unwrap_err()
        };
        let path = sample(&driver, "checkout");
        assert_eq!(path.code, Code::InvalidRequest);
        assert!(path.message.contains("not a full object path"));
        let mut tmsh = driver;
        tmsh["tmsh"] = json!(true);
        let carrier = sample(&tmsh, "/Common/checkout");
        assert_eq!(carrier.code, Code::InvalidRequest);
        assert!(carrier.message.contains("native REST driver"));
    }

    #[test]
    fn connection_sample_rejects_non_native_rest_and_invalid_ports_before_opening() {
        let tmsh = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
            "tmsh": true
        });
        let sample = |driver: &Value, port: u32| {
            let input = json!({"driver": driver, "listener_port": port});
            invoke_value("connection_sample", input).unwrap_err()
        };
        let error = sample(&tmsh, 443);
        assert_eq!(error.code, Code::InvalidRequest);
        assert!(error.message.contains("native REST driver"));
        let mut rest = tmsh;
        rest["tmsh"] = json!(false);
        let error = sample(&rest, 65_536);
        assert_eq!(error.code, Code::InvalidRequest);
    }

    #[test]
    fn a_driver_that_cannot_connect_blocks_only_its_own_authority() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/estate/checkout-rehearsal.json"
        ))
        .unwrap();
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/estate");
        let archive =
            |file: &str| json!({"kind":"archive","format":"scf","path":format!("{folder}/{file}")});
        let result = preview(json!({
            "manifest": fixture["manifest"],
            "drivers": {"east": archive("checkout.scf"), "dns": archive("missing.scf")},
        }))
        .unwrap();
        let steps = result["steps"].as_array().unwrap();
        let readable = steps
            .iter()
            .filter(|step| step["id"]["authority"] == "east")
            .count();
        for step in steps {
            let expected = match step["id"]["authority"].as_str() {
                Some("east") => "already_satisfied",
                _ => "blocked",
            };
            assert_eq!(step["action"], expected, "{step}");
        }
        let diagnostics = result["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), steps.len() - readable);
        assert!(
            diagnostics
                .iter()
                .all(|row| row["id"]["authority"] == "dns")
        );
        assert!(
            diagnostics
                .iter()
                .all(|row| row["code"] == "bigip.read.failed"
                    && row["class"] == "not-found"
                    && row["delivery"] == "not-sent")
        );
    }
}
