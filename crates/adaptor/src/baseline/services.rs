// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Evidence that the services a next step needs are running.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;

use super::Readiness;

/// A device daemon that a baseline or workload step can depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    /// The configuration daemon.
    Mcpd,
    /// The management web server.
    Httpd,
    /// The iControl REST service.
    Restjavad,
    /// The iControl LX and iApps LX service.
    Restnoded,
    /// The traffic management microkernel.
    Tmm,
    /// Advanced WAF.
    Asm,
    /// Access policy.
    Apmd,
    /// Global traffic management.
    Gtmd,
}

impl Service {
    /// The native service name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mcpd => "mcpd",
            Self::Httpd => "httpd",
            Self::Restjavad => "restjavad",
            Self::Restnoded => "restnoded",
            Self::Tmm => "tmm",
            Self::Asm => "asm",
            Self::Apmd => "apmd",
            Self::Gtmd => "gtmd",
        }
    }
}

/// The state that the service supervisor reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    /// The process is running. This does not prove that it answers requests.
    Running,
    /// The process is down.
    Down,
    /// The report was absent, ambiguous or in an unrecognised form.
    Unknown,
}

/// The reported state of each service that was read.
pub type States = BTreeMap<Service, ServiceState>;

/// What one source read about the services.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The state of each service that was asked for.
    pub states: States,
    /// The services that the device did not show to this account.
    pub refused: BTreeSet<Service>,
}

/// What the next step does with the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Change configuration through tmsh.
    Configuration,
    /// Change configuration through iControl REST.
    Rest,
    /// Use iControl LX or iApps LX, including Declarative Onboarding.
    Extensions,
    /// Pass traffic.
    Traffic,
    /// Enforce Advanced WAF policies.
    Waf,
    /// Enforce access policies.
    Access,
    /// Answer from wide IPs.
    Gtm,
}

impl Purpose {
    /// The services that must run for this step.
    #[must_use]
    pub const fn services(self) -> &'static [Service] {
        use Service::{Apmd, Asm, Gtmd, Httpd, Mcpd, Restjavad, Restnoded, Tmm};
        match self {
            Self::Configuration => &[Mcpd],
            Self::Rest => &[Mcpd, Httpd, Restjavad],
            Self::Extensions => &[Mcpd, Httpd, Restjavad, Restnoded],
            Self::Traffic => &[Mcpd, Tmm],
            Self::Waf => &[Mcpd, Tmm, Asm],
            Self::Access => &[Mcpd, Tmm, Apmd],
            Self::Gtm => &[Mcpd, Tmm, Gtmd],
        }
    }
}

/// Readiness of one device for one purpose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceReadiness {
    /// The purpose that was checked.
    pub purpose: Purpose,
    /// The local configuration, licensing and provisioning gates.
    pub baseline: Readiness,
    /// The reported state of each service that was read.
    pub services: States,
    /// Why some services are unknown, when the role of the account cannot
    /// read them.
    pub refusal: Option<Problem>,
}

impl ServiceReadiness {
    /// The needed services without positive evidence that they run.
    #[must_use]
    pub fn waiting(&self) -> Vec<Service> {
        self.purpose
            .services()
            .iter()
            .copied()
            .filter(|service| self.services.get(service) != Some(&ServiceState::Running))
            .collect()
    }

    /// Whether the configuration gate passed and every needed service runs.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.baseline.configuration_ready() && self.waiting().is_empty()
    }
}

/// Whether the device refused the read. It says so with exit status 0.
pub(crate) fn needs_root(text: &str) -> bool {
    text.trim() == "You must be root to run this command."
}

/// Reads one supervisor row, such as `restnoded    run (pid 6209) 40 days`,
/// or the form of the web server, `httpd (pid 6209) is running...`.
pub(crate) fn state(service: Service, text: &str) -> ServiceState {
    let mut rows = text.lines().filter(|line| !line.trim().is_empty());
    let (Some(row), None) = (rows.next(), rows.next()) else {
        return ServiceState::Unknown;
    };
    let mut words = row.split_ascii_whitespace();
    if words.next() != Some(service.as_str()) {
        return ServiceState::Unknown;
    }
    if service == Service::Httpd
        && let Some(pid) = row
            .strip_prefix("httpd (pid ")
            .and_then(|rest| rest.trim_end().strip_suffix(") is running..."))
    {
        return if pid.trim().parse::<u32>().is_ok_and(|pid| pid != 0) {
            ServiceState::Running
        } else {
            ServiceState::Unknown
        };
    }
    match words.next().map(|word| word.trim_end_matches(',')) {
        Some("run")
            if words.next() == Some("(pid")
                && words
                    .next()
                    .and_then(|pid| pid.strip_suffix(')'))
                    .is_some_and(|pid| pid.parse::<u32>().is_ok_and(|pid| pid != 0)) =>
        {
            ServiceState::Running
        }
        Some("down") => ServiceState::Down,
        _ => ServiceState::Unknown,
    }
}
