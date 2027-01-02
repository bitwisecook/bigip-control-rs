// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Native evidence and one-send execution for a checked software boot-volume transition.

use std::collections::BTreeSet;
use std::time::Duration;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::tmsh::{self, Setting, show::field_fmt};
use bigip_object::{Input, ObjectRef, Value};
use bigip_planner::baseline::{software::Volume, software_boot as model};
use bigip_transport::{TmshCarrier, TmshRequest};
use serde::{Deserialize, Serialize};

use super::{TmshCodec, ViaTmsh, software};
use crate::codec::zonerunner::Shell;
use crate::port::{
    ChangeSet, Evidence, Expect, Expected, Guarantee, Need, Outcome, Proof, Receipt, Recorder,
    Step, Unit, baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

const BOOT_BASELINE: &str = "boot_before";
/// The longest wait for a boot, if the call has no deadline.
const BOOT_LIMIT: Duration = Duration::from_mins(30);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewedBoot {
    scope: String,
    before: model::Evidence,
}

fn command(request: &model::Switch) -> String {
    format!("reboot volume {}", request.target().volume)
}

fn decode(unit: &Unit) -> Result<(model::Switch, ReviewedBoot), Problem> {
    let invalid = || incomplete("the software boot unit has no reviewed transition");
    let request = model::Switch::from_operations(&unit.operations)?;
    let [
        Expect {
            target,
            field,
            expected: Expected::Value(Value::Text(text)),
        },
    ] = unit.expect.as_slice()
    else {
        return Err(invalid());
    };
    let reviewed: ReviewedBoot = serde_json::from_str(text).map_err(|_| invalid())?;
    if unit.key != model::key()
        || target != &unit.key
        || field.as_deref() != Some(BOOT_BASELINE)
        || reviewed.scope.is_empty()
        || !unit.guard.is_empty()
        || !unit.joined.is_empty()
        || unit.steps
            != [Step::Tmsh {
                command: command(&request),
            }]
    {
        return Err(invalid());
    }
    request.review(&reviewed.before)?;
    Ok((request, reviewed))
}

fn not_sent(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

fn pending(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
}

fn in_doubt(receipt: &Receipt, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: Some(receipt.clone()),
        cause: cause.delivered(Delivery::MaybeDelivered),
    }
}

fn incomplete(message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.incomplete-baseline", message)
}

fn unsupported(message: &str) -> Problem {
    Problem::new(Class::Unsupported, "bigip.connection.carrier", message)
}

fn unqualified_writer() -> Problem {
    unsupported(
        "a boot into another volume needs a connection that names its one reboot writer, over a carrier that protects its replies",
    )
}

fn slot_inventory(text: &str, status: &[Volume]) -> Result<(String, bool), Problem> {
    let bad = || {
        incomplete(
            "software boot needs matching and complete default-volume and activation evidence",
        )
    };
    let (stanzas, complete) = tmsh::stanzas(text);
    if !complete || stanzas.len() != status.len() {
        return Err(bad());
    }
    let mut names = BTreeSet::new();
    let mut default_volume = None;
    let mut idle = true;
    for stanza in stanzas {
        let volume_name = stanza
            .header
            .strip_prefix("sys software volume ")
            .ok_or_else(bad)?;
        let volume = status
            .iter()
            .find(|volume| volume.name == volume_name)
            .ok_or_else(bad)?;
        if !names.insert(volume.name.as_str()) {
            return Err(bad());
        }
        let rows = tmsh::settings(&stanza.body);
        if volume.active != Some(bare_flag(&rows, "active").ok_or_else(bad)?) {
            return Err(bad());
        }
        if bare_flag(&rows, "active-requested").ok_or_else(bad)? && volume.active != Some(true) {
            idle = false;
        }
        let mut media = rows.iter().filter(|row| row.key == "media");
        let media_body = media
            .next()
            .filter(|_| media.next().is_none())
            .and_then(|row| row.value.strip_prefix('{')?.strip_suffix('}'))
            .ok_or_else(bad)?;
        let (nested, complete) = tmsh::stanzas(media_body);
        let [medium] = nested.as_slice() else {
            return Err(bad());
        };
        if !complete || medium.header != volume_name {
            return Err(bad());
        }
        if bare_flag(&tmsh::settings(&medium.body), "default-boot-location").ok_or_else(bad)?
            && default_volume.replace(volume.name.clone()).is_some()
        {
            return Err(bad());
        }
    }
    Ok((default_volume.ok_or_else(bad)?, idle))
}

fn bare_flag(rows: &[Setting], key: &str) -> Option<bool> {
    let mut flags = rows.iter().filter(|row| row.key == key);
    match flags.next() {
        None => Some(false),
        Some(row) if row.value.is_empty() && flags.next().is_none() => Some(true),
        Some(_) => None,
    }
}

fn allowed_volumes(text: &str, volumes: &[Volume]) -> Result<BTreeSet<String>, Problem> {
    let status = field_fmt(text);
    let mut allowed = BTreeSet::new();
    for (row, volume) in status.sections.iter().zip(volumes) {
        let licensed = software::flag(row, "licensed-version").ok_or_else(|| {
            incomplete("software boot needs explicit licence eligibility for every volume")
        })?;
        if licensed {
            allowed.insert(volume.name.clone());
        }
    }
    Ok(allowed)
}

fn virtual_edition(text: &str) -> bool {
    let hardware = field_fmt(text);
    let only = |header: &str, key: &str, value: &str| {
        let mut sections = hardware
            .sections
            .iter()
            .filter(|section| section.header == header);
        let Some(section) = sections.next().filter(|_| sections.next().is_none()) else {
            return false;
        };
        let mut fields = section.fields.iter().filter(|field| field.path == key);
        fields.next().is_some_and(|field| field.value == value) && fields.next().is_none()
    };
    hardware.complete
        && only(
            "sys hardware platform",
            "marketing-name",
            "BIG-IP Virtual Edition",
        )
        && only("sys hardware system-info", "platform", "Z100")
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn writer_scope(
        &self,
        before: &model::Evidence,
        request: &model::Switch,
    ) -> Result<String, Problem> {
        let carrier = self.driver.carrier();
        if !carrier.protects_replies() {
            return Err(unqualified_writer());
        }
        carrier
            .software_boot_scope(&before.boot_id, &command(request))
            .filter(|scope| !scope.is_empty())
            .ok_or_else(unqualified_writer)
    }

    pub(super) fn software_boot_units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        let request = model::Switch::from_operations(&change.operations)?;
        let key = model::key();
        let baseline = change
            .baselines
            .iter()
            .find(|baseline| baseline.key == key)
            .ok_or_else(|| incomplete("software boot has no reviewed evidence"))?;
        let before = model::observed(baseline)
            .ok_or_else(|| incomplete("software boot has no usable reviewed evidence"))?;
        request.review(&before)?;
        let scope = self.writer_scope(&before, &request)?;
        let reviewed = ReviewedBoot { scope, before };
        Ok(vec![Unit {
            key: key.clone(),
            route: model::ROUTE.into(),
            driver: None,
            guarantee: Guarantee::PerStep,
            baseline: None,
            baseline_digest: baseline_digest(baseline),
            additional_baseline: None,
            fence: String::new(),
            guard: vec![],
            joined: vec![],
            steps: vec![Step::Tmsh {
                command: command(&request),
            }],
            footprint: vec!["device.software.boot".into()],
            expect: vec![Expect {
                target: key,
                field: Some(BOOT_BASELINE.into()),
                expected: Expected::Value(Value::Text(
                    serde_json::json!(reviewed).to_string().into(),
                )),
            }],
            needs: vec![Need {
                kind: model::KIND.into(),
                operation: request.action().as_str().into(),
                route: model::ROUTE.into(),
            }],
            operations: change.operations.clone(),
        }])
    }

    fn boot_evidence(
        &self,
        call: &Call,
        unit: &Unit,
    ) -> Result<(String, model::Evidence), Problem> {
        let current =
            crate::read_codec(call, "software-boot", self, &Read::keys([unit.key.clone()]))?;
        current
            .observation(&unit.key)
            .and_then(|observation| {
                Some((baseline_digest(observation), model::observed(observation)?))
            })
            .ok_or_else(|| incomplete("software boot could not read complete device evidence"))
    }

    fn check_software_boot(&self, call: &Call, unit: &Unit) -> Result<model::Switch, Problem> {
        let (request, reviewed) = decode(unit)?;
        if self.writer_scope(&reviewed.before, &request)? != reviewed.scope {
            return Err(unqualified_writer());
        }
        let (digest, now) = self.boot_evidence(call, unit)?;
        if digest != unit.baseline_digest || now != reviewed.before {
            return Err(incomplete(
                "software boot evidence changed before submission",
            ));
        }
        if self.writer_scope(&reviewed.before, &request)? != reviewed.scope {
            return Err(unqualified_writer());
        }
        Ok(request)
    }

    pub(super) fn submit_software_boot(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let request = match self.check_software_boot(call, unit) {
            Ok(request) => request,
            Err(cause) => return not_sent(cause),
        };
        let possible = Receipt::Single {
            step: 1,
            sent: true,
        };
        if let Err(cause) = call
            .check()
            .and_then(|()| recorder.receipt(attempt, &possible))
        {
            return not_sent(cause);
        }
        let native = TmshRequest {
            command: Some(command(&request)),
            input: None,
            secret: false,
        };
        // The driver retry policy does not apply to a possible reboot.
        match self.driver.carrier().run(call, &native) {
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return in_doubt(&possible, cause),
            Ok(reply)
                if reply.exit == Some(0)
                    && reply.stdout.trim().is_empty()
                    && reply.stderr.trim().is_empty() => {}
            Ok(_) => {
                return in_doubt(
                    &possible,
                    pending("tmsh did not give the qualified reboot acknowledgement"),
                );
            }
        }
        let acknowledged = Receipt::Single {
            step: 2,
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
            return in_doubt(&possible, cause);
        }
        self.wait_for_boot(call, unit, attempt, &acknowledged)
    }

    /// Reads the device until it runs the target volume, or until the call
    /// ends. The device does not answer for a part of that time, and its
    /// evidence is not complete while its services start.
    fn wait_for_boot(&self, call: &Call, unit: &Unit, attempt: &str, receipt: &Receipt) -> Outcome {
        let limit = call.remaining().unwrap_or(BOOT_LIMIT);
        let starts = |outcome: &Outcome| {
            matches!(outcome, Outcome::InDoubt { cause, .. }
                if cause.class.is_transient()
                    || matches!(cause.class, Class::Stale | Class::Unsupported))
        };
        let read = || Ok(self.resolve_software_boot(call, unit, attempt, Some(receipt)));
        crate::task::wait(call, limit, starts, read)
            .unwrap_or_else(|cause| in_doubt(receipt, cause))
    }

    pub(super) fn resolve_software_boot(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(receipt) = receipt.filter(|receipt| receipt.sent()) else {
            return not_sent(Problem::new(
                Class::Unavailable,
                "bigip.attempt.not-sent",
                "the reboot command was not sent",
            ));
        };
        let Receipt::Single { step, .. } = receipt else {
            return in_doubt(receipt, pending("the receipt is not one of a reboot"));
        };
        let is_acknowledged = *step == 2;
        let settled = || {
            use crate::audit::{Audit, FieldAudit, Standing, Verdict};
            let (request, reviewed) = decode(unit)?;
            if self.writer_scope(&reviewed.before, &request)? != reviewed.scope {
                return Err(unqualified_writer());
            }
            let (digest, after) = self.boot_evidence(call, unit)?;
            if self.writer_scope(&reviewed.before, &request)? != reviewed.scope {
                return Err(unqualified_writer());
            }
            if !request.settled(&reviewed.before, &after) {
                return Err(pending(
                    "the same appliance does not run the target volume after a new boot",
                ));
            }
            Ok(Evidence {
                revision: None,
                digest: Some(digest),
                drift: vec![],
                clear: vec![],
                audit: Some(Audit {
                    key: unit.key.clone(),
                    attempt: attempt.into(),
                    verdict: if is_acknowledged {
                        Verdict::Incomplete
                    } else {
                        Verdict::Satisfied
                    },
                    source: "tmsh-software-boot".into(),
                    revision: None,
                    fence_generation: None,
                    fields: vec![FieldAudit {
                        path: "active-volume".into(),
                        baseline: serde_json::json!(request.source()).to_string(),
                        after: serde_json::json!(request.target()).to_string(),
                        current: serde_json::json!(request.target()).to_string(),
                        standing: Standing::After,
                    }],
                }),
            })
        };
        match settled() {
            Ok(readback) if is_acknowledged => Outcome::Committed {
                attempt: attempt.into(),
                readback,
            },
            Ok(readback) => Outcome::Satisfied { readback },
            Err(cause) => in_doubt(receipt, cause),
        }
    }

    fn boot_instance(&self, call: &Call) -> Result<String, Problem> {
        let missing = || {
            unsupported(
                "the protected tmsh carrier cannot report the operating system boot instance",
            )
        };
        let reply = ViaTmsh(&self.driver)
            .sh(
                call,
                "cat /proc/sys/kernel/random/boot_id",
                None,
                crate::steps::TMSH_READ.class,
            )
            .map_err(|error| {
                if error.class == Class::Unsupported {
                    missing()
                } else {
                    error
                }
            })?;
        if reply.exit != Some(0) {
            return Err(missing());
        }
        let text = std::str::from_utf8(&reply.stdout).map_err(|_| missing())?;
        Ok(text.trim().into())
    }

    pub(super) fn read_software_boot_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        if *key != model::key() || !self.driver.carrier().protects_replies() {
            return Err(unsupported(
                "software boot needs protected tmsh evidence for the device-wide key",
            ));
        }
        let boot_id = self.boot_instance(call)?;
        let appliance = self.local_device(call)?.member;
        let sync = self.software_read(call, "show /cm sync-status field-fmt")?;
        let sync = field_fmt(&sync.stdout);
        let [sync_status] = sync.sections.as_slice() else {
            return Err(unsupported(
                "software boot needs explicit standalone HA status",
            ));
        };
        if !sync.complete
            || sync_status.header != "cm cmi-sync-status"
            || sync_status
                .fields
                .iter()
                .filter(|field| field.path == "mode")
                .count()
                != 1
            || sync_status.field("mode") != Some("standalone")
        {
            return Err(unsupported(
                "software boot needs explicit standalone HA status",
            ));
        }
        self.require_single_slot_boot_platform(call)?;
        let status = self.software_read(call, software::VOLUMES)?;
        let volumes = software::volumes(&status.stdout)?;
        let allowed_volumes = allowed_volumes(&status.stdout, &volumes)?;
        let listing = self.software_read(call, "list /sys software volume all-properties")?;
        let (default_volume, idle) = slot_inventory(&listing.stdout, &volumes)?;
        let ready = super::Source::baseline_readiness(self, call)?.is_some_and(|state| {
            state.configuration_ready()
                && state.license == Some(true)
                && state.provision == Some(true)
        });
        if self.boot_instance(call)? != boot_id {
            return Err(incomplete(
                "the boot instance changed while reading software boot evidence",
            ));
        }

        let mut input = Input::new(key.kind.clone(), "/device");
        input.words.insert(
            model::STATE.into(),
            serde_json::json!(model::Evidence {
                appliance,
                boot_id,
                standalone: true,
                idle,
                ready,
                default_volume,
                allowed_volumes,
                volumes,
            })
            .to_string()
            .into(),
        );
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    fn require_single_slot_boot_platform(&self, call: &Call) -> Result<(), Problem> {
        let reply = self.software_read(call, software::HARDWARE)?;
        if virtual_edition(&reply.stdout) {
            return Ok(());
        }
        Err(unsupported(
            "software boot preview supports only positively identified BIG-IP Virtual Edition platforms",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "sys software status HD1.1 {
        active yes
        licensed-version yes
        status complete
        volume HD1.1
    }
    sys software status HD1.2 {
        active no
        licensed-version no
        status complete
        volume HD1.2
    }";

    const LISTING: &str = "sys software volume HD1.1 {
        active
        active-requested
        media {
            HD1.1 {
                default-boot-location
                media hd
            }
        }
    }
    sys software volume HD1.2 {
        media {
            HD1.2 {
                media hd
            }
        }
    }";

    #[test]
    fn a_virtual_edition_needs_its_name_and_its_platform() {
        const VE: &str = "sys hardware platform {
            marketing-name \"BIG-IP Virtual Edition\"
        }
        sys hardware system-info {
            platform Z100
        }";
        assert!(virtual_edition(VE));
        for (old, new) in [
            ("Z100", "C117"),
            ("Virtual Edition", "i4800"),
            ("system-info", "platform"),
            ("platform Z100", "platform Z100\n platform C117"),
        ] {
            assert!(!virtual_edition(&VE.replace(old, new)), "{new}");
        }
    }

    #[test]
    fn native_boot_markers_and_explicit_license_flags() {
        let volumes = software::volumes(STATUS).unwrap();
        assert_eq!(
            slot_inventory(LISTING, &volumes).unwrap(),
            ("HD1.1".into(), true)
        );
        assert_eq!(
            allowed_volumes(STATUS, &volumes).unwrap(),
            BTreeSet::from(["HD1.1".into()])
        );
        let pending = LISTING.replace(
            "HD1.2 {\n        media",
            "HD1.2 {\n        active-requested\n        media",
        );
        assert_eq!(
            slot_inventory(&pending, &volumes).unwrap(),
            ("HD1.1".into(), false)
        );
        assert!(slot_inventory(&LISTING.replace("default-boot-location", ""), &volumes).is_err());
        assert!(slot_inventory(&LISTING.replace("active\n", "active yes\n"), &volumes).is_err());
        assert!(allowed_volumes(&STATUS.replace("licensed-version yes", ""), &volumes).is_err());
    }
}
