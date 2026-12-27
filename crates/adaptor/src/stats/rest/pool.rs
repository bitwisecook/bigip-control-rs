// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Live status for one named pool and the member endpoints reported for it.

use std::{net::IpAddr, str::FromStr};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_conf_tree::value::IPAddress;
use bigip_driver_rest::routes::{EndpointPath, bind_catalogued};
use bigip_transport::HttpExchange;
use serde::Serialize;
use serde_json::Value;

use super::RestSamples;
use crate::stats::{NativeRow, rest_rows};

const POOL_STATS: &str = "/mgmt/tm/ltm/pool/{resource-id}/stats";
const MEMBER_STATS: &str = "/mgmt/tm/ltm/pool/{resource-id}/members/stats";

/// A full pool path and its two bound statistics routes.
#[derive(Clone, Debug)]
pub struct PoolTarget {
    name: String,
    pool: EndpointPath,
    members: EndpointPath,
}

impl FromStr for PoolTarget {
    type Err = Problem;

    fn from_str(name: &str) -> Result<Self, Problem> {
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "pool health requires a full, unambiguous pool path",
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
        Ok(Self {
            name: name.into(),
            pool: bind_catalogued(POOL_STATS, &[name]).map_err(|_| invalid())?,
            members: bind_catalogued(MEMBER_STATS, &[name]).map_err(|_| invalid())?,
        })
    }
}

/// Native status words. A missing field stays absent. Availability and
/// administrative enablement are separate properties.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PoolStatus {
    /// The native availability word.
    pub availability: Option<String>,
    /// The administrative enablement word.
    pub enabled: Option<String>,
    /// The native status explanation.
    pub reason: Option<String>,
}

impl PoolStatus {
    fn from_row(row: &NativeRow) -> Option<Self> {
        let value = |field: &str| row.get(field).map(ToString::to_string);
        let status = Self {
            availability: value("status.availabilityState"),
            enabled: value("status.enabledState"),
            reason: value("status.statusReason"),
        };
        (status.availability.is_some() || status.enabled.is_some() || status.reason.is_some())
            .then_some(status)
    }
}

/// One member endpoint reported by the pool's native statistics.
/// The configured member or node name is not established by these statistics.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PoolMemberHealth {
    /// The address reported by the member statistics.
    pub address: IpAddr,
    /// The native route domain, when the address includes it.
    pub route_domain: Option<u32>,
    /// The native port.
    pub port: u16,
    /// The member's reported status words.
    pub status: PoolStatus,
}

impl PoolMemberHealth {
    fn from_row(row: &NativeRow, pool: &str) -> Option<Self> {
        if row.get("poolName")?.as_ref() != pool {
            return None;
        }
        let native_address = row.get("addr")?;
        let address = IPAddress::try_parse(native_address)?;
        if native_address.contains('%') && address.route_domain.is_none() {
            return None;
        }
        Some(Self {
            address: address.addr,
            route_domain: address.route_domain,
            port: row.get("port")?.parse().ok()?,
            status: PoolStatus::from_row(row)?,
        })
    }
}

/// Live statistics for one pool. The pool and member responses come from
/// separate reads of the same verified appliance. These rows describe native
/// status at read time and do not establish configured membership.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PoolHealth {
    /// The responding member and running build.
    pub device: DeviceIdentity,
    /// The verified full pool path.
    pub pool: String,
    /// The pool's reported status words.
    pub status: PoolStatus,
    /// The member endpoints visible in the statistics reply.
    pub members: Vec<PoolMemberHealth>,
    /// The API status warning for the pool read, if the device supplied one.
    pub pool_warning: Option<String>,
    /// The API status warning for the member read, if the device supplied one.
    pub members_warning: Option<String>,
}

impl<E: HttpExchange> RestSamples<E> {
    /// Reads the named pool and its member statistics. The response must
    /// identify the selected pool in the pool row and in each member row.
    ///
    /// # Errors
    /// The problem of either REST read, a changed appliance identity, or a
    /// reply whose origin, pool identity or rows could not be verified.
    pub fn pool_health(&self, call: &Call, target: &PoolTarget) -> Result<PoolHealth, Problem> {
        let pool_path = target.pool.as_str();
        let (status, pool_warning) = self.read(call, pool_path, None, |body, warning| {
            let rows = self.pool_rows(body, pool_path)?;
            let [row] = rows.as_slice() else {
                return None;
            };
            if row.get("tmName")?.as_ref() != target.name {
                return None;
            }
            Some((PoolStatus::from_row(row)?, warning))
        })?;

        let members_path = target.members.as_str();
        let (members, members_warning) = self.read(call, members_path, None, |body, warning| {
            let rows = self.pool_rows(body, members_path)?;
            let members = rows
                .iter()
                .map(|row| PoolMemberHealth::from_row(row, &target.name))
                .collect::<Option<Vec<_>>>()?;
            Some((members, warning))
        })?;

        Ok(PoolHealth {
            device: self.identity.clone(),
            pool: target.name.clone(),
            status,
            members,
            pool_warning,
            members_warning,
        })
    }

    fn pool_rows(&self, body: &Value, path: &str) -> Option<Vec<NativeRow>> {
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
