// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Failover commands through tmsh.

use bigip_call::{Call, Problem};
use bigip_object::ObjectRef;
use bigip_planner::baseline::failover::{self as model, FailoverStep, Mode, Observed};
use bigip_planner::baseline::step::incomplete;
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use super::device_step::NativeStep;
use super::trust;
use crate::port::Step;

const MODE: &str = "show /sys failover";
const GROUPS: &str = "cd / ; show cm traffic-group recursive field-fmt";

/// The mode from `Failover active for 1d 02:03:04`. The time is not state.
fn mode(text: &str) -> Option<Mode> {
    let mut rows = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Failover "));
    let word = rows.next()?.split_whitespace().next()?;
    match (word, rows.next()) {
        ("active", None) => Some(Mode::Active),
        ("standby", None) => Some(Mode::Standby),
        ("forced_offline" | "forced-offline", None) => Some(Mode::ForcedOffline),
        _ => None,
    }
}

impl NativeStep for FailoverStep {
    const NAME: &'static str = "failover";

    fn operation(&self) -> String {
        match self {
            Self::Standby { .. } => "standby".into(),
            Self::Offline => "offline".into(),
            Self::Online => "online".into(),
        }
    }

    fn footprint(&self) -> String {
        match self {
            Self::Standby { traffic_group, .. } => format!("device.failover.{traffic_group}"),
            Self::Offline | Self::Online => "device.failover".into(),
        }
    }

    fn native(&self, _: &Observed) -> Result<Step, Problem> {
        Ok(Step::Tmsh {
            command: match self {
                Self::Standby {
                    traffic_group,
                    device,
                } => format!(
                    "run /sys failover standby traffic-group {traffic_group} device {device}"
                ),
                Self::Offline => "run /sys failover offline persist".into(),
                Self::Online => "run /sys failover online".into(),
            },
        })
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        if *key != model::key() {
            return Err(incomplete("a device has one failover state"));
        }
        let devices = codec.software_read(call, trust::DEVICES)?;
        let mode_text = codec.software_read(call, MODE)?;
        let groups = codec.software_read(call, GROUPS)?;
        let (local, _) = trust::devices(&devices.stdout)
            .ok_or_else(|| incomplete("the device did not report its own name"))?;
        Ok(Observed {
            local,
            mode: mode(&mode_text.stdout),
            traffic_groups: crate::baseline::ha::traffic_groups(&groups.stdout)?,
        })
    }
}
