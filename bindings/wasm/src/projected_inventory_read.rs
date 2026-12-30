// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The bounded REST inventory exchange driven by an asynchronous host.

use std::time::SystemTime;

use bigip_control::{
    Call, Class, Delivery, DeviceIdentity, Problem,
    clock::Moment,
    driver::rest::{local_member, software_version},
    managed::{InventoryPages, ProjectedInventory},
};
use bigip_control_protocol::driver::rest::inventory_wire;
use serde_json::Value;
use wasm_bindgen::prelude::*;

const VERSION: &str = "/mgmt/tm/sys/version";
const MEMBER: &str = "/mgmt/tm/cm/device";
const MAX_REPLY: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
enum Phase {
    BeforeVersion,
    BeforeMember,
    Pages,
    AfterVersion,
    AfterMember,
    Done,
}

fn error(class: Class, code: &str, message: &str) -> JsValue {
    problem(Problem::new(class, code, message))
}

fn problem(problem: Problem) -> JsValue {
    JsValue::from_str(&bigip_control::record::record(&problem.into()).to_string())
}

fn invalid(message: &str) -> JsValue {
    error(Class::Invalid, "bigip.wasm.argument", message)
}

/// An inventory scan through a GET exchange supplied by the browser host.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeProjectedInventoryRead {
    expected: DeviceIdentity,
    authority: String,
    time: SystemTime,
    pages: Option<InventoryPages>,
    phase: Option<Phase>,
}

#[wasm_bindgen]
impl NativeProjectedInventoryRead {
    /// Validates a selection and pins the expected member and software build.
    ///
    /// # Errors
    /// The selection or expected identity is invalid.
    #[wasm_bindgen(constructor)]
    pub fn new(
        selection: &str,
        member: String,
        version: String,
        build: String,
    ) -> Result<Self, JsValue> {
        if [&member, &version, &build]
            .into_iter()
            .any(|value| value.is_empty() || value.contains('\0'))
        {
            return Err(invalid("expected a member, version and build"));
        }
        let request = inventory_wire::selection(
            serde_json::from_str(selection).map_err(|_| invalid("invalid inventory selection"))?,
        )
        .map_err(|_| invalid("invalid inventory selection"))?;
        let authority = request.authority.clone();
        let pages = InventoryPages::new(request).map_err(problem)?;
        Ok(Self {
            expected: DeviceIdentity {
                member,
                version,
                build,
            },
            authority,
            time: SystemTime::UNIX_EPOCH + Moment::now().wall,
            pages: Some(pages),
            phase: Some(Phase::BeforeVersion),
        })
    }

    /// The relative path of the next GET, or undefined when closed.
    #[must_use]
    #[wasm_bindgen(js_name = nextPath)]
    pub fn next_path(&self) -> Option<String> {
        match self.phase? {
            Phase::BeforeVersion | Phase::AfterVersion => Some(VERSION.into()),
            Phase::BeforeMember | Phase::AfterMember => Some(MEMBER.into()),
            Phase::Pages => self
                .pages
                .as_ref()?
                .next_path()
                .map(|path| path.as_str().into()),
            Phase::Done => None,
        }
    }

    /// Offers one reply to the requested GET. A refusal closes the scan.
    ///
    /// # Errors
    /// The response was unexpected, oversized, unsuccessful or inconsistent.
    pub fn accept(&mut self, path: &str, status: u16, body: &[u8]) -> Result<(), JsValue> {
        let expected_path = self.next_path();
        let phase = self
            .phase
            .take()
            .ok_or_else(|| invalid("inventory scan is closed"))?;
        if expected_path.as_deref() != Some(path) {
            return Err(invalid("unexpected inventory response path"));
        }
        if !(200..300).contains(&status) {
            let class = match status {
                401 => Class::Unauthenticated,
                403 => Class::Denied,
                _ => Class::Refused,
            };
            return Err(problem(
                Problem::new(
                    class,
                    "bigip.rest.reply",
                    format!("inventory GET returned HTTP {status}"),
                )
                .delivered(Delivery::Answered),
            ));
        }
        if body.len() > MAX_REPLY {
            return Err(error(
                Class::Exhausted,
                "bigip.inventory.budget",
                "inventory reply exceeds 16 MiB",
            ));
        }
        let reply: Value = serde_json::from_slice(body).map_err(|_| {
            error(
                Class::Integrity,
                "bigip.rest.reply",
                "inventory reply is not JSON",
            )
        })?;
        let next = match phase {
            Phase::BeforeVersion | Phase::AfterVersion => {
                if !software_version(&reply).is_some_and(|(version, build)| {
                    version == self.expected.version && build == self.expected.build
                }) {
                    return Err(identity_changed());
                }
                if matches!(phase, Phase::BeforeVersion) {
                    Phase::BeforeMember
                } else {
                    Phase::AfterMember
                }
            }
            Phase::BeforeMember | Phase::AfterMember => {
                if local_member(&reply).as_deref() != Some(&self.expected.member) {
                    return Err(identity_changed());
                }
                if matches!(phase, Phase::BeforeMember) {
                    Phase::Pages
                } else {
                    Phase::Done
                }
            }
            Phase::Pages => {
                let pages = self
                    .pages
                    .as_mut()
                    .ok_or_else(|| invalid("inventory scan is closed"))?;
                pages.accept(&Call::new(), reply).map_err(problem)?;
                if pages.next_path().is_some() {
                    Phase::Pages
                } else {
                    Phase::AfterVersion
                }
            }
            Phase::Done => return Err(invalid("inventory scan is complete")),
        };
        self.phase = Some(next);
        Ok(())
    }

    /// Returns copied evidence after all pages and both identity checks.
    ///
    /// # Errors
    /// The scan is incomplete, refused a reply, or was previously finished.
    pub fn finish(&mut self) -> Result<String, JsValue> {
        if !matches!(self.phase.take(), Some(Phase::Done)) {
            return Err(invalid("inventory scan is incomplete"));
        }
        let pages = self
            .pages
            .take()
            .ok_or_else(|| invalid("inventory scan is closed"))?;
        Ok(inventory_wire::output(&ProjectedInventory {
            authority: self.authority.clone(),
            identity: self.expected.clone(),
            read_at: self.time,
            observations: pages.finish().map_err(problem)?,
        })
        .to_string())
    }
}

fn identity_changed() -> JsValue {
    problem(
        Problem::new(
            Class::Integrity,
            "bigip.device.identity-changed",
            "the inventory reply does not match the reviewed appliance or build",
        )
        .delivered(Delivery::Answered),
    )
}
