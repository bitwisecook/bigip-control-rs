// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Named application statistics from the verified REST member.

use std::{num::NonZeroUsize, str::FromStr, time::SystemTime};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_driver_rest::routes::{EndpointPath, bind_catalogued};
use bigip_object::{Kind, Value};
use bigip_transport::HttpExchange;
use serde_json::Value as Json;

use super::{DecodeLimit, RestSamples};
use crate::stats::{
    Driver, NativeRow, Role, Sort, StatId, Statistic, rest_rows, statistics, value,
};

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
        let endpoint = named_endpoint(VIRTUAL_STATS, name)?;
        Ok(Self {
            name: name.into(),
            endpoint,
        })
    }
}

fn named_endpoint(template: &str, name: &str) -> Result<EndpointPath, Problem> {
    let invalid = || {
        Problem::new(
            Class::Invalid,
            "bigip.transport.request",
            "named statistics require a full, unambiguous object path",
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
    bind_catalogued(template, &[name]).map_err(|_| invalid())
}

/// The kind and attachment side of a configured SSL profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsProfileKind {
    /// Client-side SSL profile statistics.
    ClientSsl,
    /// Server-side SSL profile statistics.
    ServerSsl,
}

impl TlsProfileKind {
    fn native(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ClientSsl => (
                "ltm/profile/client-ssl",
                "/mgmt/tm/ltm/profile/client-ssl/{resource-id}/stats",
                "tm:ltm:profile:client-ssl:client-sslstats",
            ),
            Self::ServerSsl => (
                "ltm/profile/server-ssl",
                "/mgmt/tm/ltm/profile/server-ssl/{resource-id}/stats",
                "tm:ltm:profile:server-ssl:server-sslstats",
            ),
        }
    }
}

/// One full SSL profile path and its named statistics route.
#[derive(Clone, Debug)]
pub struct TlsProfileTarget {
    kind: TlsProfileKind,
    name: String,
    endpoint: EndpointPath,
}

impl TlsProfileTarget {
    /// Binds the exact profile kind and full path.
    /// # Errors
    /// The path must be a full, unambiguous object path.
    pub fn new(kind: TlsProfileKind, name: &str) -> Result<Self, Problem> {
        let endpoint = named_endpoint(kind.native().1, name)?;
        Ok(Self {
            kind,
            name: name.into(),
            endpoint,
        })
    }
}

/// One reported statistic, normalised by the same catalogue as the view facet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectStatistic {
    /// Stable statistic identity. Client and server IDs are distinct.
    pub id: StatId,
    /// Catalogue unit, for example bytes, packets or connections.
    pub unit: Box<str>,
    /// Counter, gauge, maximum or other catalogue type.
    pub sort: Sort,
    /// The normalised native value.
    pub value: Value,
}

/// A virtual-server measurement from the statistics catalogue.
pub type VirtualStatistic = ObjectStatistic;

/// Statistics for one SSL profile on a verified member.
///
/// A profile can serve more than one virtual server. This sample describes
/// the profile's totals. It gives no per-listener allocation or reset epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsProfileStatistics {
    /// The responding member and running build.
    pub device: DeviceIdentity,
    /// The verified full profile path.
    pub profile: String,
    /// The SSL profile kind.
    pub kind: TlsProfileKind,
    /// The exact relative REST statistics route.
    pub route: String,
    /// The host time after receipt and identity verification.
    pub received_at: SystemTime,
    /// Reported measurements with catalogue-defined semantics.
    pub values: Vec<ObjectStatistic>,
    /// Returned fields that the catalogue normaliser could not interpret.
    pub refused: Vec<StatId>,
    /// The API status warning if the device supplied one.
    pub warning: Option<String>,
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
        let route = target.endpoint.as_str();
        let StatsFields {
            values,
            refused,
            warning,
        } = self.named_stats(call, VIRTUAL_KIND, route, &target.name, None, |statistic| {
            matches!(statistic.sort, Sort::Counter | Sort::Gauge | Sort::Maximum)
                || matches!(
                    statistic.id.name(),
                    "status.availability" | "status.enabled" | "status.reason"
                )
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
    /// Reads statistics for one named Client SSL or Server SSL profile.
    /// Preserves unknown counter semantics as unclassified numbers.
    /// # Errors
    /// The problem of the named REST read, a changed member or build, or an
    /// unverified reply origin, kind or profile name.
    pub fn tls_profile_statistics(
        &self,
        call: &Call,
        target: &TlsProfileTarget,
    ) -> Result<TlsProfileStatistics, Problem> {
        let (kind, _, reply_kind) = target.kind.native();
        let route = target.endpoint.as_str();
        let StatsFields {
            values,
            refused,
            warning,
        } = self.named_stats(
            call,
            kind,
            route,
            &target.name,
            Some(reply_kind),
            |statistic| {
                matches!(
                    statistic.sort,
                    Sort::Counter | Sort::Gauge | Sort::Maximum | Sort::Number
                )
            },
        )?;
        Ok(TlsProfileStatistics {
            device: self.identity.clone(),
            profile: target.name.clone(),
            kind: target.kind,
            route: route.into(),
            received_at: SystemTime::now(),
            values,
            refused,
            warning,
        })
    }

    fn named_stats(
        &self,
        call: &Call,
        kind: &str,
        route: &str,
        target_name: &str,
        reply_kind: Option<&str>,
        accepts: impl Fn(&Statistic) -> bool,
    ) -> Result<StatsFields, Problem> {
        let kind = Kind::new(kind);
        let catalogue = statistics();
        let name_key = catalogue
            .rows_of(&kind)
            .and_then(|rows| rows.keys.get(&Driver::Rest))
            .and_then(|keys| match keys.as_slice() {
                [key] if key.role == Role::Name => Some(key),
                _ => None,
            })
            .ok_or_else(|| {
                crate::stats::unsupported(format!(
                    "the named REST statistics of {kind} have no exact native identity"
                ))
                .delivered(Delivery::NotSent)
            })?;

        let limit = DecodeLimit {
            bytes: NonZeroUsize::new(64 * 1024).expect("named statistics limit is positive"),
            code: "bigip.stats.reply-limit",
        };
        self.read(call, route, Some(limit), |body, warning| {
            if let Some(expected) = reply_kind {
                body.get("kind")?
                    .as_str()
                    .filter(|actual| *actual == expected)?;
                body.get("selfLink")?.as_str()?;
            }
            let rows = self.checked_stats_rows(body, route)?;
            let [row] = rows.as_slice() else {
                return None;
            };
            let name = name_key.names.iter().find_map(|field| row.get(field))?;
            if name.as_ref() != target_name {
                return None;
            }

            let mut values = Vec::new();
            let mut refused = Vec::new();
            for statistic in catalogue.of(&kind).filter(|statistic| accepts(statistic)) {
                let Some(form) = statistic.forms.get(&Driver::Rest) else {
                    continue;
                };
                let Some(text) = row.get(&form.name) else {
                    continue;
                };
                match value(statistic, form, text) {
                    Some(value) => values.push(ObjectStatistic {
                        id: statistic.id.clone(),
                        unit: statistic.unit.clone(),
                        sort: statistic.sort,
                        value,
                    }),
                    None => refused.push(statistic.id.clone()),
                }
            }
            Some(StatsFields {
                values,
                refused,
                warning,
            })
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

struct StatsFields {
    values: Vec<ObjectStatistic>,
    refused: Vec<StatId>,
    warning: Option<String>,
}

#[cfg(test)]
mod tests;
