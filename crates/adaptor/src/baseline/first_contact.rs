// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! First contact through the device's verified management connection.

use std::sync::Arc;

use crate::port::{Evidence, Outcome, Proof, Receipt, Recorder, Unit, next_check};
use bigip_call::{Call, Class, Delivery, Problem, secret::SecretToken};
use bigip_driver_rest::RestDriver;
use bigip_planner::baseline::first_contact::{Password, ROUTE};
use bigip_secrets::SecretResolver;
use bigip_transport::HttpExchange;

/// Evidence from trying a supplied bootstrap credential once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialState {
    /// The credential could read the version of the device.
    Active,
    /// The device explicitly says the password expired and points to its change endpoint.
    Expired,
    /// The response supplies neither evidence of login nor evidence of expiration.
    Unconfirmed {
        /// The HTTP status of the response.
        status: u16,
    },
}

impl CredentialState {
    /// The public state name and the HTTP status that supplied it.
    #[must_use]
    pub const fn parts(self) -> (&'static str, u16) {
        match self {
            Self::Active => ("active", 200),
            Self::Expired => ("expired", 401),
            Self::Unconfirmed { status } => ("unconfirmed", status),
        }
    }
}

/// A probe tied to the configured account and management connection.
#[derive(Clone)]
pub struct Probe {
    account: String,
    origin: String,
    rest: Arc<RestDriver<Arc<dyn HttpExchange>>>,
}

impl std::fmt::Debug for Probe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Probe")
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}

impl Probe {
    /// Connects the plain carrier, before a token session exists.
    #[must_use]
    pub fn new(
        account: &str,
        authority: &str,
        exchange: Arc<dyn HttpExchange>,
        resolver: Option<Arc<dyn SecretResolver>>,
    ) -> Self {
        let rest = RestDriver::new(exchange);
        let rest = match resolver {
            Some(resolver) => rest.with_secrets(resolver),
            None => rest,
        };
        Self {
            account: account.into(),
            origin: crate::stored_digest(&serde_json::json!([authority, account])),
            rest: Arc::new(rest),
        }
    }

    /// Inspects the configured account using a token for the current credential.
    /// # Errors
    /// The connection, secret resolver or transport problem.
    pub fn inspect(&self, call: &Call, current: &SecretToken) -> Result<CredentialState, Problem> {
        self.rest
            .probe_login(call, &self.account, current, classify)
    }

    /// Builds the bound credential edits for this account.
    /// # Errors
    /// Invalid account or versioned references.
    pub fn password_edits(
        &self,
        current: SecretToken,
        replacement: SecretToken,
    ) -> Result<[bigip_planner::Edit; 3], Problem> {
        bigip_planner::baseline::first_contact::password(
            &self.account,
            self.origin.clone(),
            current,
            replacement,
        )
    }

    pub(crate) fn check_unit<'a>(&self, unit: &'a Unit) -> Result<Password<'a>, Problem> {
        if unit.route != ROUTE || !unit.joined.is_empty() || !unit.guard.is_empty() {
            return Err(unsupported());
        }
        let password = Password::from_operations(&unit.operations)?;
        if unit.key != unit.operations[0].target
            || self.account != password.account
            || self.origin != password.origin
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the first-contact management origin or account changed",
            ));
        }
        self.rest.carries_secrets()?;
        Ok(password)
    }

    pub(crate) fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let password = match self.check_unit(unit) {
            Ok(password) => password,
            Err(cause) => {
                return Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                };
            }
        };
        let mut receipt = None;
        let result = self.rest.change_expired_password(
            call,
            password.account,
            password.current,
            password.replacement,
            |status, body| classify(status, body) == CredentialState::Expired,
            || {
                let sent = Receipt::Single {
                    step: 1,
                    sent: true,
                };
                recorder.receipt(attempt, &sent)?;
                receipt = Some(sent);
                Ok(())
            },
        );
        match result {
            Ok(200) => {
                let acknowledged = Receipt::Single {
                    step: 2,
                    sent: true,
                };
                if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
                    return in_doubt(receipt, cause);
                }
                self.resolve(call, unit, attempt, Some(&acknowledged))
            }
            Err(cause) if receipt.is_none() || cause.delivery == Delivery::NotSent => {
                Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                }
            }
            Err(cause) => in_doubt(receipt, cause),
            Ok(status) => in_doubt(
                receipt,
                unknown(&format!(
                    "the password change replied with HTTP {status} without confirming it"
                )),
            ),
        }
    }

    pub(crate) fn resolve(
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
                    "the password change was not sent",
                ),
            };
        };
        let Receipt::Single { step: 1 | 2, .. } = receipt else {
            return in_doubt(
                Some(receipt.clone()),
                unknown("the first-contact receipt has an unexpected shape"),
            );
        };
        let state = match self
            .check_unit(unit)
            .and_then(|password| self.inspect(call, password.replacement))
        {
            Ok(state) => state,
            Err(cause) => return in_doubt(Some(receipt.clone()), cause),
        };
        if state != CredentialState::Active {
            return in_doubt(
                Some(receipt.clone()),
                unknown("the replacement credential is unconfirmed"),
            );
        }
        let readback = Evidence {
            revision: None,
            digest: None,
            drift: vec![],
            clear: vec![],
            audit: None,
        };
        if matches!(receipt, Receipt::Single { step: 2, .. }) {
            Outcome::Committed {
                attempt: attempt.into(),
                readback,
            }
        } else {
            Outcome::Satisfied { readback }
        }
    }
}

pub(crate) fn units(change: &crate::port::ChangeSet) -> Result<Vec<Unit>, Problem> {
    use crate::port::{Guarantee, Step};
    let password = Password::from_operations(&change.operations)?;
    Ok(vec![Unit {
        key: change.operations[0].target.clone(),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![Step::Rest {
            method: "PATCH".into(),
            path: format!("/mgmt/shared/authz/users/{}", password.account),
            body: serde_json::Value::Null,
        }],
        footprint: vec![format!(
            "device.management-account.{}.password",
            password.account
        )],
        expect: vec![],
        needs: vec![],
        operations: change.operations.clone(),
    }])
}

pub(crate) fn unsupported() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.connection.carrier",
        "no compatible REST connection for first contact",
    )
}

fn unknown(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
}

fn in_doubt(receipt: Option<Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt,
        cause: cause.delivered(Delivery::MaybeDelivered),
    }
}

fn classify(status: u16, body: &[u8]) -> CredentialState {
    use serde_json::Value as Json;

    let response: Json = serde_json::from_slice(body).unwrap_or(Json::Null);
    if status == 401
        && response["code"] == 401
        && response["message"].as_str()
            == Some(
                "Authentication failed: Password expired. Update password via /mgmt/shared/authz/users.",
            )
    {
        return CredentialState::Expired;
    }
    if status == 200
        && response["entries"].as_object().is_some_and(|entries| {
            entries.len() == 1
                && entries.values().any(|entry| {
                    let fields = &entry["nestedStats"]["entries"];
                    ["Version", "Build"].iter().all(|field| {
                        fields[field]["description"]
                            .as_str()
                            .is_some_and(|text| !text.is_empty())
                    })
                })
        })
    {
        return CredentialState::Active;
    }
    CredentialState::Unconfirmed { status }
}
