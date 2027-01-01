// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only estate lab input. Each configured command must open a root shell
//! across authenticated SSH, with pre-verified host keys on both hops.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use bigip_control::baseline::ha::GroupAudit;
use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::estate::definitions::Digest;
use bigip_control::transport::{Connection, TmshCarrier, TmshReply, TmshRequest};
use bigip_control::{Call, Class, Problem};
use serde_json::json;
use support::{Shell, ShellTmsh};

struct ProtectedRead(ShellTmsh);

impl TmshCarrier for ProtectedRead {
    fn protects_replies(&self) -> bool {
        // This harness accepts only an authenticated SSH test route. The
        // operator must pin the appliance and jump host before invoking it.
        true
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let allowed = request.command.as_ref().is_some_and(|command| {
            command == "show sys version"
                // The exact wrapped ha.py read command from the Tmsh codec.
                || Digest::of("estate.lab-read-command", command)
                    .is_ok_and(|digest| digest.to_string() == "0b0b09dfccdd6c8b0c3c9293b49159a7b0ab264fd463e570d160537f98163dcb")
        });
        if request.input.is_some() || !allowed {
            return Err(Problem::new(
                Class::Denied,
                "bigip.qualify.read-only",
                "the estate lab reader only permits native inventory evidence",
            ));
        }
        self.0.run(call, request)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let drivers = [("lab1", "BIGIP_SHELL_A"), ("lab2", "BIGIP_SHELL_B")].map(|(name, route)| {
        (
            name,
            TmshDriver::new(Connection::tmsh(ProtectedRead(ShellTmsh::new(
                Shell::from_var(route),
            )))),
        )
    });
    let adaptor = Adaptor::open(drivers, Providers::in_memory())?;
    let call = Call::new();
    let group = "/Common/control-ha";
    let observed = ["lab1", "lab2"]
        .into_iter()
        .map(|name| Ok((name, adaptor.device(name)?.config_sync_group(&call, group)?)))
        .collect::<Result<BTreeMap<_, _>, bigip_control::Error>>()?;
    let names = observed
        .values()
        .map(|status| status.local.as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        names.len(),
        2,
        "each read must identify a distinct physical peer"
    );
    let members_match = observed.values().all(|status| {
        status
            .members
            .keys()
            .map(String::as_str)
            .eq(names.iter().copied())
    });
    let revision = observed["lab1"].members.values().flatten().next().cloned();
    let comparison = revision
        .map(|expected| {
            GroupAudit {
                group: group.into(),
                peers: observed
                    .iter()
                    .map(|(name, status)| ((*name).into(), status.local.clone()))
                    .collect(),
                expected,
            }
            .inspect(|name, _| Ok::<_, Problem>(observed[name].clone()))
        })
        .transpose()?;
    assert!(!comparison.as_ref().is_some_and(|result| result.converged) || members_match);
    println!(
        "{}",
        json!({
            "group": group,
            "peerMembers": observed.iter().map(|(name, status)| (*name, status.members.keys().collect::<Vec<_>>())).collect::<BTreeMap<_, _>>(),
            "expectedMembersPresent": members_match,
            "revisionCompared": comparison.is_some(),
            "converged": comparison.is_some_and(|result| result.converged),
        })
    );
    Ok(())
}
