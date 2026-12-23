// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Service state through `show /sys service`.

use bigip_call::{Call, Class, Problem};
use bigip_transport::{TmshCarrier, TmshRequest};

use super::TmshCodec;
use crate::baseline::services::{Report, Service, ServiceState, needs_root, state};

impl<C: TmshCarrier> TmshCodec<C> {
    pub(super) fn read_services(
        &self,
        call: &Call,
        services: &[Service],
    ) -> Result<Report, Problem> {
        let mut report = Report::default();
        for &service in services {
            let request = TmshRequest {
                command: Some(format!("show /sys service {}", service.as_str())),
                input: None,
                secret: false,
            };
            let found = match self
                .driver
                .run(call, &request, crate::steps::TMSH_READ.class)
            {
                Ok(reply) if needs_root(&reply.stdout) => {
                    report.refused.insert(service);
                    ServiceState::Unknown
                }
                Ok(reply) => state(service, &reply.stdout),
                Err(problem) if problem.class == Class::NotFound => ServiceState::Unknown,
                Err(problem) => return Err(problem),
            };
            report.states.insert(service, found);
        }
        Ok(report)
    }
}
