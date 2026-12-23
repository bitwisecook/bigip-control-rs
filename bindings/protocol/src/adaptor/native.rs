// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The preview of an estate over the drivers of its authorities.

use std::collections::BTreeMap;

use bigip_control::{
    ObjectId, Problem,
    blocking::Providers,
    estate::{Manifest, ObservationSource, Plan, ReaderPreview, lifecycle::Observation},
};
use serde::Deserialize;
use serde_json::Value;

use crate::{ConnectedDriver, Failure, adaptor::session::Session, refused_input};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectedPreview {
    manifest: Manifest,
}

pub(crate) fn preview_with_drivers(
    input: Value,
    drivers: BTreeMap<String, ConnectedDriver>,
    providers: &Providers,
) -> Result<Value, Failure> {
    let ConnectedPreview { manifest } = serde_json::from_value(input)?;
    Ok(serde_json::to_value(preview_estate(
        manifest, drivers, providers,
    )?)?)
}

/// Compares a manifest with the devices and archives of its authorities.
///
/// # Errors
/// The manifest or the set of drivers is not valid. A read that fails is a diagnostic.
pub fn preview_estate(
    manifest: Manifest,
    drivers: BTreeMap<String, ConnectedDriver>,
    providers: &Providers,
) -> Result<ReaderPreview, Failure> {
    // Refuse an unknown authority before any session connects to a device.
    if let Some(id) = drivers
        .keys()
        .find(|id| !manifest.authorities.contains_key(*id))
    {
        return Err(Failure::invalid(format!("unknown authority {id}")));
    }
    let plan = Plan::build(manifest).map_err(refused_input)?;
    let sessions: BTreeMap<_, _> = drivers
        .into_iter()
        .map(|(id, driver)| (id, Reader(Session::open(&driver, providers))))
        .collect();
    let readers = sessions
        .iter()
        .map(|(id, reader)| (id.as_str(), reader as &dyn ObservationSource))
        .collect();
    plan.preview_readers(&readers).map_err(refused_input)
}

/// A driver that cannot connect fails the reads of its own authority, and the
/// other authorities stay readable.
struct Reader(Result<Session, Problem>);

impl ObservationSource for Reader {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem> {
        let session = self.0.as_ref().map_err(Clone::clone)?;
        ObservationSource::observe(session, writer, id, projection)
    }
}

#[cfg(test)]
mod tests {
    use bigip_control::{driver::archive::ArchiveDriver, transport::Connection};
    use serde_json::json;

    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../../../fixtures/estate/checkout-rehearsal.json"
        ))
        .unwrap()
    }

    #[test]
    fn an_unknown_authority_is_refused_before_a_read() {
        let archive = || {
            let driver = ArchiveDriver::new(Connection::file("missing.scf"));
            BTreeMap::from([("north".to_owned(), ConnectedDriver::Archive(driver.into()))])
        };
        let input = json!({"manifest": fixture()["manifest"]});
        let error = preview_with_drivers(input, archive(), &Providers::in_memory()).unwrap_err();
        assert_eq!(error.message, "unknown authority north");
    }

    #[test]
    fn a_driver_that_cannot_connect_blocks_only_its_own_authority() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/estate");
        let archive = |file: &str| {
            let connection = Connection::file(format!("{folder}/{file}"));
            ConnectedDriver::Archive(ArchiveDriver::new(connection).into())
        };
        let drivers = BTreeMap::from([
            ("east".to_owned(), archive("checkout.scf")),
            ("dns".to_owned(), archive("missing.scf")),
        ]);
        let input = json!({"manifest": fixture()["manifest"]});
        let result = preview_with_drivers(input, drivers, &Providers::in_memory()).unwrap();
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
