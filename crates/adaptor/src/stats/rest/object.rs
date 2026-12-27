// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Named application statistics from the verified REST member.

use std::{str::FromStr, time::SystemTime};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_driver_rest::routes::{EndpointPath, bind_catalogued};
use bigip_object::{Kind, Value};
use bigip_transport::HttpExchange;
use serde_json::Value as Json;

use super::RestSamples;
use crate::stats::{Driver, NativeRow, Role, Sort, StatId, rest_rows, statistics, value};

const VIRTUAL_KIND: &str = "ltm/virtual";
const VIRTUAL_STATS: &str = "/mgmt/tm/ltm/virtual/{resource-id}/stats";

/// One full virtual-server path and its named statistics route.
#[derive(Clone, Debug)]
pub struct VirtualTarget {
    name: String,
    endpoint: EndpointPath,
}

impl FromStr for VirtualTarget {
    type Err = Problem;

    fn from_str(name: &str) -> Result<Self, Problem> {
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "named statistics require a full, unambiguous virtual-server path",
            )
            .delivered(Delivery::NotSent)
        };
        if !name
            .strip_prefix('/')
            .is_some_and(|path| path.contains('/'))
            || name.contains('~')
        {
            return Err(invalid());
        }
        let endpoint = bind_catalogued(VIRTUAL_STATS, &[name]).map_err(|_| invalid())?;
        Ok(Self {
            name: name.into(),
            endpoint,
        })
    }
}

/// One reported statistic, normalised by the same catalogue as the view facet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualStatistic {
    /// Stable statistic identity. Client and server IDs are distinct.
    pub id: StatId,
    /// Catalogue unit, for example bytes, packets or connections.
    pub unit: Box<str>,
    /// Counter, gauge, maximum or other catalogue type.
    pub sort: Sort,
    /// The normalised native value.
    pub value: Value,
}

/// Statistics for one virtual server on a verified member.
///
/// This is a point-in-time measurement of the virtual server. It gives no
/// evidence about a shared profile's totals or the counter reset epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualStatistics {
    /// The responding member and running build.
    pub device: DeviceIdentity,
    /// The verified full virtual-server path.
    pub virtual_server: String,
    /// The exact relative REST statistics route.
    pub route: String,
    /// The host time after receipt and identity verification.
    pub received_at: SystemTime,
    /// Only fields reported and normalised by the catalogue.
    pub values: Vec<VirtualStatistic>,
    /// Returned fields that the catalogue normaliser could not interpret.
    pub refused: Vec<StatId>,
    /// The API status warning if the device supplied one.
    pub warning: Option<String>,
}

impl<E: HttpExchange> RestSamples<E> {
    /// Reads one virtual server's client, server and status statistics.
    /// Missing values remain absent. A returned zero remains a measurement.
    ///
    /// # Errors
    /// The problem of the named REST read, a changed member or build, or a
    /// reply whose origin or virtual-server identity cannot be verified.
    pub fn virtual_statistics(
        &self,
        call: &Call,
        target: &VirtualTarget,
    ) -> Result<VirtualStatistics, Problem> {
        let kind = Kind::new(VIRTUAL_KIND);
        let catalogue = statistics();
        let name_key = catalogue
            .rows_of(&kind)
            .and_then(|rows| rows.keys.get(&Driver::Rest))
            .and_then(|keys| match keys.as_slice() {
                [key] if key.role == Role::Name => Some(key),
                _ => None,
            })
            .ok_or_else(|| {
                crate::stats::unsupported(
                    "the virtual-server REST statistics have no exact native identity".into(),
                )
                .delivered(Delivery::NotSent)
            })?;

        let route = target.endpoint.as_str();
        let (values, refused, warning) = self.read(call, route, None, |body, warning| {
            let rows = self.checked_stats_rows(body, route)?;
            let [row] = rows.as_slice() else {
                return None;
            };
            let name = name_key.names.iter().find_map(|field| row.get(field))?;
            if name.as_ref() != target.name {
                return None;
            }

            let mut values = Vec::new();
            let mut refused = Vec::new();
            for statistic in catalogue.of(&kind).filter(|statistic| {
                matches!(statistic.sort, Sort::Counter | Sort::Gauge | Sort::Maximum)
                    || matches!(
                        statistic.id.name(),
                        "status.availability" | "status.enabled" | "status.reason"
                    )
            }) {
                let Some(form) = statistic.forms.get(&Driver::Rest) else {
                    continue;
                };
                let Some(text) = row.get(&form.name) else {
                    continue;
                };
                match value(statistic, form, text) {
                    Some(value) => values.push(VirtualStatistic {
                        id: statistic.id.clone(),
                        unit: statistic.unit.clone(),
                        sort: statistic.sort,
                        value,
                    }),
                    None => refused.push(statistic.id.clone()),
                }
            }
            Some((values, refused, warning))
        })?;
        Ok(VirtualStatistics {
            device: self.identity.clone(),
            virtual_server: target.name.clone(),
            route: route.into(),
            received_at: SystemTime::now(),
            values,
            refused,
            warning,
        })
    }
    pub(super) fn checked_stats_rows(&self, body: &Json, path: &str) -> Option<Vec<NativeRow>> {
        if let Some(link) = body.get("selfLink") {
            let returned = self.driver.exchange().page_path(link.as_str()?)?;
            let returned = returned
                .split_once('?')
                .map_or(returned.as_str(), |(path, _)| path);
            if returned != path {
                return None;
            }
        }
        if body.get("nextLink").is_some_and(|link| !link.is_null()) {
            return None;
        }
        let entries = body.get("entries")?.as_object()?;
        let rows = rest_rows(body).rows;
        let direct = entries
            .values()
            .all(|field| field.get("nestedStats").is_none());
        let expected = if direct {
            usize::from(!entries.is_empty())
        } else {
            entries.len()
        };
        let consistent_total = body.get("totalItems").is_none_or(|total| {
            total.as_u64().and_then(|total| usize::try_from(total).ok()) == Some(rows.len())
        });
        (rows.len() == expected && consistent_total).then_some(rows)
    }
}

#[cfg(test)]
mod tests;
