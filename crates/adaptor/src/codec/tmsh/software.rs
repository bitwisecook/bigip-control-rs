// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one-send software installation path for an inactive boot volume.

use std::time::Duration;

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_conf_tree::tmsh::show::{Section, field_fmt};
use bigip_object::{Input, ObjectRef, Value};
use bigip_planner::baseline::software::{
    self as model, Image, Install, Inventory, Release, Reviewed, Volume,
};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use serde::{Deserialize, Serialize};

use super::{SameDevice, TmshCodec, ViaTmsh};
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::codec::zonerunner::Shell;
use crate::files::Digest;
use crate::port::{
    ChangeSet, Evidence, Expect, Expected, Guarantee, Need, Outcome, Proof, Receipt, Recorder,
    Step, Unit, baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

const IMAGES: &str = "list /sys software image";
pub(super) const MEMBERS: &str = "list /cm device recursive self-device base-mac";
pub(crate) const REST_MEMBERS: &str = "/mgmt/tm/cm/device?$select=selfDevice,baseMac";
pub(super) const HARDWARE: &str = "show /sys hardware field-fmt";
pub(crate) const REST_HARDWARE: &str = "/mgmt/tm/sys/hardware";
pub(super) const VOLUMES: &str = "show /sys software status field-fmt";
const AFTER: &str = "install-readback";
/// The longest wait for an install, if the call has no deadline.
const INSTALL_LIMIT: Duration = Duration::from_hours(1);

/// What the target volume shows after the install command.
enum Progress {
    Done(Box<Evidence>),
    /// The device still has work to do. The status of the volume, if it has one.
    Running(Option<String>),
    /// The status of an install that failed. It is always that of this install,
    /// because the preview needs `complete` on each volume.
    Failed(String),
}

/// Whether a status reports a failure, such as `failed (Software compatibility
/// tests failed.)`. Each other text can come before `complete`.
fn is_failure(status: &str) -> bool {
    status.trim_start().starts_with("failed")
}

fn incomplete(message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.incomplete-baseline", message)
}

fn field<'a>(section: &'a Section, key: &str) -> Option<&'a str> {
    let mut fields = section.fields.iter().filter(|field| field.path == key);
    let text = fields.next()?.value.trim();
    (!text.is_empty() && fields.next().is_none()).then_some(text)
}

fn release(section: &Section) -> Option<Release> {
    let [Some(product), Some(version), Some(build)] = ["product", "version", "build"]
        .map(|key| field(section, key).filter(|word| *word != "none"))
    else {
        return None;
    };
    Some(Release {
        product: product.into(),
        version: version.into(),
        build: build.into(),
    })
}

pub(super) fn flag(section: &Section, key: &str) -> Option<bool> {
    match field(section, key) {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => None,
    }
}

fn images(text: &str) -> Result<Vec<Image>, Problem> {
    let parsed = field_fmt(text);
    if !parsed.complete {
        return Err(incomplete(
            "the staged software image listing is incomplete",
        ));
    }
    parsed
        .sections
        .iter()
        .map(|section| {
            let name = section
                .header
                .strip_prefix("sys software image ")
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    incomplete("the staged software image listing has an unexpected row")
                })?;
            Ok(Image {
                name: name.into(),
                release: release(section),
                verified: flag(section, "verified"),
            })
        })
        .collect()
}

pub(super) fn volumes(text: &str) -> Result<Vec<Volume>, Problem> {
    let parsed = field_fmt(text);
    if !parsed.complete || parsed.sections.is_empty() {
        return Err(incomplete("the boot volume status is incomplete"));
    }
    parsed
        .sections
        .iter()
        .map(|section| {
            let name = section
                .header
                .strip_prefix("sys software status ")
                .filter(|name| Some(*name) == field(section, "volume"))
                .ok_or_else(|| incomplete("the boot volume row does not identify its location"))?;
            Ok(Volume {
                name: name.into(),
                active: flag(section, "active"),
                release: release(section),
                empty: ["product", "version", "build"]
                    .into_iter()
                    .all(|key| field(section, key) == Some("none")),
                status: field(section, "status").map(str::to_owned),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct After {
    running: Volume,
    previous: Volume,
    release: Release,
}

impl From<Reviewed<'_>> for After {
    fn from(reviewed: Reviewed<'_>) -> Self {
        Self {
            running: reviewed.running.clone(),
            previous: reviewed.target.into_owned(),
            release: reviewed.release.clone(),
        }
    }
}

fn install_step(install: &Install, after: &After) -> Step {
    // The device refuses `create-volume` for a volume that exists.
    let create = if after.previous.exists() {
        ""
    } else {
        " create-volume"
    };
    Step::Tmsh {
        command: format!(
            "install /sys software image {} volume {}{create}",
            install.image(),
            install.volume(),
        ),
    }
}

pub(super) fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let install = Install::from_operations(&change.operations)?;
    let target = model::key();
    let baseline = change
        .baselines
        .iter()
        .find(|baseline| baseline.key == target)
        .ok_or_else(|| incomplete("software installation has no reviewed inventory"))?;
    let inventory = model::observed(baseline)
        .ok_or_else(|| incomplete("software installation has no usable inventory"))?;
    let after = After::from(install.review(&inventory)?);
    Ok(vec![Unit {
        key: target.clone(),
        route: model::ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![install_step(&install, &after)],
        footprint: vec![format!("device.software.volume.{}", install.volume())],
        expect: vec![Expect {
            target,
            field: Some(AFTER.into()),
            expected: Expected::Value(Value::Text(serde_json::json!(after).to_string().into())),
        }],
        needs: vec![Need {
            kind: model::KIND.into(),
            operation: "install".into(),
            route: model::ROUTE.into(),
        }],
        operations: change.operations.clone(),
    }])
}

fn decode(unit: &Unit) -> Result<(Install, After), Problem> {
    let invalid = || incomplete("the software unit has no reviewed install and readback");
    let install = Install::from_operations(&unit.operations)?;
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
    let after: After = serde_json::from_str(text).map_err(|_| invalid())?;
    if unit.key != model::key()
        || target != &unit.key
        || field.as_deref() != Some(AFTER)
        || after.previous.name != install.volume()
        || after.previous.active != Some(false)
        || after.running.active != Some(true)
        || !unit.guard.is_empty()
        || !unit.joined.is_empty()
        || unit.steps != [install_step(&install, &after)]
    {
        return Err(invalid());
    }
    Ok((install, after))
}

pub(super) fn local_member(text: &str) -> Option<String> {
    local_device_record(text).map(|(_, member)| member)
}

fn local_device_record(text: &str) -> Option<(String, String)> {
    let report = field_fmt(text);
    if !report.complete {
        return None;
    }
    let mut local = None;
    for section in &report.sections {
        let name = section
            .header
            .strip_prefix("cm device ")
            .filter(|name| !name.is_empty())?;
        match field(section, "self-device")? {
            "false" => {}
            "true" if local.is_none() => local = Some((name, field(section, "base-mac")?)),
            _ => return None,
        }
    }
    let (name, mac) = local?;
    let name = if name.starts_with('/') {
        name.to_owned()
    } else {
        format!("/{name}")
    };
    Some((name, member(mac)?))
}

/// As [`local_member`], from a reply of iControl REST.
pub(crate) fn rest_member(reply: &serde_json::Value) -> Option<String> {
    let devices = reply["items"].as_array()?.iter();
    let mut local =
        devices.filter(|device| device["selfDevice"] == true || device["selfDevice"] == "true");
    let device = local.next().filter(|_| local.next().is_none())?;
    member(device["baseMac"].as_str()?)
}

/// The same value as [`local_member`] from [`HARDWARE`], for an account that
/// sees no device object. The reply also has registration data, so keep and
/// report only this value.
pub(super) fn hardware_member(text: &str) -> Option<String> {
    let report = field_fmt(text);
    let platform = |section: &&Section| section.header == "sys hardware platform";
    let mut platforms = report.sections.iter().filter(platform);
    let platform = platforms.next().filter(|_| platforms.next().is_none())?;
    member(field(platform, "base-mac").filter(|_| report.complete)?)
}

/// As [`hardware_member`], from a reply of iControl REST.
pub(crate) fn rest_hardware_member(reply: &serde_json::Value) -> Option<String> {
    fn find<'a>(value: &'a serde_json::Value, found: &mut Vec<&'a str>) {
        for (name, value) in value.as_object().into_iter().flatten() {
            match value["description"].as_str() {
                Some(mac) if name == "baseMac" => found.push(mac),
                _ => find(value, found),
            }
        }
    }
    let mut found = vec![];
    find(reply, &mut found);
    let [mac] = found[..] else {
        return None;
    };
    member(mac)
}

fn member(mac: &str) -> Option<String> {
    let octets = mac.split(':').collect::<Vec<_>>();
    if octets.len() != 6
        || !octets
            .iter()
            .all(|octet| octet.len() == 2 && octet.bytes().all(|byte| byte.is_ascii_hexdigit()))
        || octets.iter().all(|octet| *octet == "00")
    {
        return None;
    }
    Some(format!("baseMac:{}", mac.to_ascii_lowercase()))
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

fn still_runs(status: Option<&str>) -> Problem {
    let shown = status.map_or_else(String::new, |status| {
        format!(", and the volume shows `{status}`")
    });
    pending(&format!(
        "the wait for the install ended before the install did{shown}: the install still runs on the device, so check this run again and do not send it again"
    ))
}

/// The outcome of what the volume shows in one reading.
fn settled(progress: Progress, unit: &Unit, attempt: &str, receipt: &Receipt) -> Outcome {
    match progress {
        Progress::Done(readback) => Outcome::Committed {
            attempt: attempt.into(),
            readback: *readback,
        },
        Progress::Running(status) => in_doubt(receipt, still_runs(status.as_deref())),
        Progress::Failed(status) => match decode(unit) {
            Err(cause) => in_doubt(receipt, cause),
            Ok((install, _)) => Outcome::Refused {
                step: Some(0),
                problem: Problem::new(
                    Class::Refused,
                    "bigip.commit.failed",
                    format!(
                        "the install on {} did not succeed: {status}. The volume can be without its earlier release",
                        install.volume()
                    ),
                )
                .delivered(Delivery::Answered)
                .target(unit.key.to_string()),
            },
        },
    }
}

impl<C: TmshCarrier> TmshCodec<C> {
    pub(super) fn software_read(&self, call: &Call, command: &str) -> Result<TmshReply, Problem> {
        self.driver.run(
            call,
            &TmshRequest {
                command: Some(command.into()),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        )
    }

    fn software_inventory(&self, call: &Call) -> Result<Inventory, Problem> {
        Ok(Inventory {
            images: images(&self.software_read(call, IMAGES)?.stdout)?,
            volumes: volumes(&self.software_read(call, VOLUMES)?.stdout)?,
        })
    }

    pub(super) fn read_software_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        if *key != model::key() {
            return Err(incomplete("there is one software inventory key per device"));
        }
        let mut input = Input::new(key.kind.clone(), "/device");
        input.words.insert(
            model::STATE.into(),
            serde_json::json!(self.software_inventory(call)?)
                .to_string()
                .into(),
        );
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    fn image_digest(&self, call: &Call, install: &Install) -> Result<(), Problem> {
        let path = format!("/shared/images/{}", install.image());
        let bad = || incomplete("the staged software image has no verified SHA-256 digest");
        // Use the installer connection. Install::new restricts the name
        // to a basename without shell metacharacters.
        let reply = ViaTmsh(&self.driver)
            .sh(
                call,
                &format!("sha256sum -- {path}"),
                None,
                crate::steps::TMSH_READ.class,
            )
            .map_err(|_| bad())?;
        if reply.exit != Some(0) {
            return Err(bad());
        }
        let text = std::str::from_utf8(&reply.stdout).map_err(|_| bad())?;
        let digest = Digest::from_hex(text.split_whitespace().next().unwrap_or_default())
            .map_err(|_| bad())?;
        if digest.as_str() != install.sha256() {
            return Err(Problem::new(
                Class::Stale,
                "bigip.file.digest",
                "the staged ISO no longer matches the reviewed SHA-256 digest",
            ));
        }
        Ok(())
    }

    pub(super) fn local_device(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let reply = self.software_read(call, MEMBERS)?;
        self.device_of(call, local_member(&reply.stdout))
    }

    pub(super) fn named_local_device(
        &self,
        call: &Call,
    ) -> Result<(String, DeviceIdentity), Problem> {
        let reply = self.software_read(call, MEMBERS)?;
        let (name, member) = local_device_record(&reply.stdout)
            .ok_or_else(|| incomplete("the listing does not identify one local device"))?;
        Ok((name, self.device_of(call, Some(member))?))
    }

    /// As [`Self::local_device`], also for an account of one partition. tmsh
    /// gives it an empty list without an error, and REST gives the device.
    pub(super) fn local_device_of_step(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let reply = self.software_read(call, MEMBERS)?;
        if !reply.stdout.trim().is_empty() {
            return self.device_of(call, local_member(&reply.stdout));
        }
        let SameDevice(rest) = self.rest.as_ref().ok_or_else(|| {
            incomplete(
                "tmsh shows no device to this account, so the local device is not known; add a REST driver of the same device, or use an account that can read /cm device",
            )
        })?;
        self.device_of(call, rest_member(&rest.get(call, REST_MEMBERS)?))
    }

    fn device_of(&self, call: &Call, member: Option<String>) -> Result<DeviceIdentity, Problem> {
        let member =
            member.ok_or_else(|| incomplete("the listing does not identify one local device"))?;
        let running = crate::Source::identity(self, call)?;
        if running.version.is_empty() || running.build.is_empty() {
            return Err(incomplete("the device did not report its running build"));
        }
        Ok(DeviceIdentity {
            member,
            version: running.version,
            build: running.build,
        })
    }

    fn verify_install_device(&self, call: &Call, device: &DeviceIdentity) -> Result<(), Problem> {
        if self.local_device(call)? != *device {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the software installation belongs to another device or build",
            ));
        }
        Ok(())
    }

    fn check_install(&self, call: &Call, unit: &Unit) -> Result<DeviceIdentity, Problem> {
        let (install, after) = decode(unit)?;
        self.require_software_connection()?;
        let device = self.local_device(call)?;
        if after.running.release.as_ref().is_none_or(|release| {
            release.version != device.version || release.build != device.build
        }) {
            return Err(incomplete(
                "the running build differs from the reviewed volume",
            ));
        }
        self.image_digest(call, &install)?;
        // Check the volume after hashing the ISO, which may take a while.
        let current = crate::read_codec(
            call,
            "software-install",
            self,
            &Read::keys([unit.key.clone()]),
        )?;
        let observed = current
            .observation(&unit.key)
            .filter(|observed| baseline_digest(observed) == unit.baseline_digest)
            .and_then(model::observed)
            .ok_or_else(|| incomplete("the software inventory changed before submission"))?;
        if After::from(install.review(&observed)?) != after {
            return Err(incomplete(
                "the software install readback changed before submission",
            ));
        }
        self.verify_install_device(call, &device)?;
        Ok(device)
    }

    pub(super) fn submit_software(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let device = match self.check_install(call, unit) {
            Ok(device) => device,
            Err(cause) => return not_sent(cause),
        };
        let [Step::Tmsh { command }] = unit.steps.as_slice() else {
            return not_sent(incomplete("the software unit has no install command"));
        };
        let receipt = Receipt::SoftwareInstall {
            device: Some(device.clone()),
            acknowledged: false,
        };
        if let Err(cause) = call
            .check()
            .and_then(|()| recorder.receipt(attempt, &receipt))
        {
            return not_sent(cause);
        }
        let request = TmshRequest {
            command: Some(command.clone()),
            input: None,
            secret: false,
        };
        match self
            .driver
            .run(call, &request, bigip_call::RetryClass::Once)
        {
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return in_doubt(&receipt, cause),
            Ok(reply) if reply.exit == Some(0) && reply.stdout.trim().is_empty() => {}
            Ok(_) => {
                return in_doubt(
                    &receipt,
                    pending("tmsh did not give the expected install acknowledgement"),
                );
            }
        }
        let acknowledged = Receipt::SoftwareInstall {
            device: Some(device),
            acknowledged: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
            return in_doubt(&receipt, cause);
        }
        self.wait_for_install(call, unit, attempt, &acknowledged)
    }

    /// Reads the volume until the install ends, or until the call ends.
    fn wait_for_install(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
    ) -> Outcome {
        let Receipt::SoftwareInstall {
            device: Some(device),
            ..
        } = receipt
        else {
            return in_doubt(receipt, pending("the install names no device"));
        };
        let mut last = None;
        let limit = call.remaining().unwrap_or(INSTALL_LIMIT);
        let found = crate::task::wait(
            call,
            limit,
            |progress| matches!(progress, Progress::Running(_)),
            || {
                let progress = self.software_result(call, unit, attempt, device)?;
                if let Progress::Running(status) = &progress {
                    last.clone_from(status);
                }
                Ok(progress)
            },
        );
        match found {
            Err(cause) if !cause.class.is_transient() => in_doubt(receipt, cause),
            Ok(Progress::Running(_)) | Err(_) => in_doubt(receipt, still_runs(last.as_deref())),
            Ok(progress) => settled(progress, unit, attempt, receipt),
        }
    }

    pub(super) fn resolve_software(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(receipt) = receipt.filter(|receipt| receipt.sent()) else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the install command was not sent",
                ),
            };
        };
        let Receipt::SoftwareInstall {
            device: Some(device),
            acknowledged: true,
        } = receipt
        else {
            return in_doubt(
                receipt,
                pending("the software installation has no device-bound acknowledgement"),
            );
        };
        match self.software_result(call, unit, attempt, device) {
            Ok(progress) => settled(progress, unit, attempt, receipt),
            Err(cause) => in_doubt(receipt, cause),
        }
    }

    fn software_result(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        device: &DeviceIdentity,
    ) -> Result<Progress, Problem> {
        self.require_software_connection()?;
        let (install, after) = decode(unit)?;
        self.verify_install_device(call, device)?;
        let current = volumes(&self.software_read(call, VOLUMES)?.stdout)?;
        self.verify_install_device(call, device)?;
        let mut running = current.iter().filter(|volume| volume.active == Some(true));
        if running.next() != Some(&after.running) || running.next().is_some() {
            return Err(incomplete(
                "the running boot volume changed after the install command",
            ));
        }
        let mut target = current
            .iter()
            .filter(|volume| volume.name == install.volume());
        // A new volume shows only after the install made it.
        let Some(volume) = target.next() else {
            return Ok(Progress::Running(None));
        };
        if volume.active != Some(false) || target.next().is_some() {
            return Err(incomplete("the target is not one inactive boot volume"));
        }
        match volume.status.as_deref() {
            Some(status) if is_failure(status) => return Ok(Progress::Failed(status.into())),
            // The old release shows `complete` until the install starts.
            Some("complete") if volume.release.as_ref() == Some(&after.release) => {}
            status => return Ok(Progress::Running(status.map(str::to_owned))),
        }
        let release = serde_json::json!(after.release).to_string();
        Ok(Progress::Done(Box::new(Evidence {
            revision: None,
            digest: None,
            drift: vec![],
            clear: vec![],
            audit: Some(Audit {
                key: unit.key.clone(),
                attempt: attempt.into(),
                verdict: Verdict::Incomplete,
                source: "tmsh-software-status".into(),
                revision: None,
                fence_generation: None,
                fields: vec![FieldAudit {
                    path: install.volume().into(),
                    baseline: serde_json::json!(after.previous.release).to_string(),
                    after: release.clone(),
                    current: release,
                    standing: Standing::After,
                }],
            }),
        })))
    }

    fn require_software_connection(&self) -> Result<(), Problem> {
        if self.driver.carrier().protects_replies() {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "software installation and recovery need a protected management connection",
        ))
    }
}
