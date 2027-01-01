// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::TmshCarrier;

use crate::stats::persistence::{PersistenceCount, PersistenceQuery, count};

use super::TmshCodec;

impl<C: TmshCarrier> TmshCodec<C> {
    pub(super) fn read_persistence_count(
        &self,
        call: &Call,
        query: &PersistenceQuery,
    ) -> Result<PersistenceCount, Problem> {
        let command = query.command()?;
        if !self.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Denied,
                "bigip.connection.carrier",
                "persistence evidence requires protected device replies",
            )
            .delivered(Delivery::NotSent));
        }
        let read_started_at = bigip_call::clock::wall_time();
        let device = self.local_device(call)?;
        // A retry would sample a later table and could extend the lifetime of
        // a drain decision. Keep this query to one native exchange.
        let one = call.clone().retry(call.retry_policy().clone().attempts(1));
        let reply = self.software_read(&one, &command).map_err(|problem| {
            // The native diagnostic can include parts of the table.
            Problem::new(
                problem.class,
                &problem.code,
                "the native persistence read failed",
            )
            .delivered(problem.delivery)
            .source("tmsh")
        })?;
        if !reply.stderr.trim().is_empty() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.persistence.reply",
                "the native persistence read reported a diagnostic",
            )
            .delivered(Delivery::Answered)
            .source("tmsh"));
        }
        let records = count(&reply.stdout)?;
        let after = self
            .local_device(call)
            .map_err(|problem| problem.delivered(Delivery::Answered))?;
        if after != device {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the persistence response belongs to another device or build",
            )
            .delivered(Delivery::Answered));
        }
        Ok(PersistenceCount {
            device,
            query: query.clone(),
            read_started_at,
            records,
        })
    }
}
