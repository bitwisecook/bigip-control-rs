// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Licence activation through tmsh, and the reload of a licence text through
//! the shell of the same device.

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::ObjectRef;
use bigip_planner::baseline::license::{LicenseFile, LicenseStep, Observed, Running};
use bigip_secrets::zeroize::{Zeroize as _, Zeroizing};
use bigip_transport::{ShellRequest, TmshCarrier, TmshRequest};

use super::device_step::{NativeStep, redacted};
use super::{TmshCodec, ViaTmsh};
use crate::baseline::license;
use crate::codec::zonerunner::Shell as _;
use crate::port::Step;

const FILE: &str = "/config/bigip.license";
const CHANGED: i32 = 3;
const DAMAGED: i32 = 4;

fn activation(key: &str) -> String {
    format!("install /sys license registration-key {key}")
}

/// The script of a reload. The text comes on standard input. The file changes
/// only if it still has the reviewed content and the whole text arrived.
fn reload(before: &LicenseFile, text_sha256: &str) -> String {
    let (unchanged, mode, owner) = match before {
        LicenseFile::Absent => (format!("[ ! -e {FILE} ]"), "600".to_owned(), "0:0".into()),
        LicenseFile::Sha256(digest) => (
            format!("printf '%s  %s\\n' {digest} {FILE} | sha256sum -c --status"),
            format!("--reference={FILE}"),
            format!("--reference={FILE}"),
        ),
    };
    // The status of `reloadlic` must not read as one of the two refusals.
    format!(
        "umask 077; new={FILE}.control; trap 'rm -f $new' EXIT; \
         {unchanged} || exit {CHANGED}; \
         cat > $new && printf '%s  %s\\n' {text_sha256} $new | sha256sum -c --status || exit {DAMAGED}; \
         chown {owner} $new && chmod {mode} $new && sync && mv -f $new {FILE} && reloadlic > /dev/null 2>&1 || exit 1"
    )
}

impl NativeStep for LicenseStep {
    const NAME: &'static str = "license";

    fn operation(&self) -> String {
        match self {
            Self::Activate { .. } => "activate",
            Self::Reload { .. } => "reload",
        }
        .into()
    }

    fn footprint(&self) -> String {
        "device.license".into()
    }

    fn native(&self, before: &Observed) -> Result<Step, Problem> {
        match self {
            Self::Activate { key, .. } => Ok(Step::Tmsh {
                command: activation(&format!("<secret {key}>")),
            }),
            Self::Reload {
                text, text_sha256, ..
            } => {
                let file = before.file.as_ref().ok_or_else(|| {
                    bigip_planner::baseline::step::incomplete("the licence file was not read")
                })?;
                Ok(Step::Shell {
                    command: reload(file, text_sha256),
                    input: Some(format!("<secret {text}>")),
                })
            }
        }
    }

    fn secret<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
    ) -> Result<Option<Zeroizing<String>>, Problem> {
        let (token, digest) = match self {
            Self::Activate {
                key,
                registration_sha256,
            } => {
                codec.driver.protects_input()?;
                (key, registration_sha256)
            }
            Self::Reload {
                text, text_sha256, ..
            } => {
                if codec.shell.is_none() {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.connection.carrier",
                        "a licence reload needs a shell of the same device beside its tmsh driver",
                    )
                    .delivered(Delivery::NotSent));
                }
                (text, text_sha256)
            }
        };
        let value = codec.step_secret(token)?;
        // A key goes in a tmsh command, so its form is checked here too.
        let usable = matches!(self, Self::Reload { .. }) || license::is_registration_key(&value);
        if usable && license::sha256(&value) == *digest {
            return Ok(Some(value));
        }
        Err(Problem::new(
            Class::Stale,
            "bigip.file.digest",
            format!("the value for {token} is not the one that was reviewed"),
        )
        .delivered(Delivery::NotSent))
    }

    fn send<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
        before: &Observed,
        secret: Option<&str>,
    ) -> Result<(), Problem> {
        let missing =
            || bigip_planner::baseline::step::incomplete("the licence step has no resolved value");
        let secret = secret.ok_or_else(missing)?;
        let step = self.native(before)?;
        let Step::Shell { command, .. } = step else {
            return codec.send_step_secret(call, &Zeroizing::new(activation(secret)));
        };
        let shell = codec.shell.as_ref().ok_or_else(missing)?;
        let mut request = ShellRequest::new(&command).input(secret.as_bytes().to_vec());
        request.secret = true;
        let reply = shell.0.run(call, &request);
        request.input.zeroize();
        let refused = |class, code, message: &str| {
            Err(Problem::new(class, code, message).delivered(Delivery::Answered))
        };
        match reply.map_err(redacted)?.exit {
            Some(0) => Ok(()),
            Some(CHANGED) => refused(
                Class::Stale,
                "bigip.preview.changed",
                "the licence file changed after the review",
            ),
            Some(DAMAGED) => refused(
                Class::Integrity,
                "bigip.file.digest",
                "the device did not receive the whole licence text",
            ),
            _ => Err(Problem::new(
                Class::Unavailable,
                "bigip.commit.unknown",
                "the licence reload did not report success",
            )
            .delivered(Delivery::MaybeDelivered)),
        }
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        if *key != bigip_planner::baseline::license::key() {
            return Err(bigip_planner::baseline::step::incomplete(
                "a device has one licence",
            ));
        }
        let running = match codec.driver.run(
            call,
            &TmshRequest {
                command: Some("show /sys license field-fmt".into()),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        ) {
            Ok(reply) => license::running(&reply.stdout),
            Err(error) if license::not_loaded(&error) => Some(Running::NotLoaded),
            Err(error) => return Err(license::read_error(&error)),
        };
        let ready = crate::Source::baseline_readiness(codec, call)?.and_then(|ready| ready.license);
        // An account without a shell can still activate a key.
        let file = ViaTmsh(&codec.driver)
            .sh(
                call,
                &format!("if [ -e {FILE} ]; then sha256sum < {FILE}; else echo absent; fi"),
                None,
                crate::steps::TMSH_READ.class,
            )
            .ok()
            .filter(|reply| reply.exit == Some(0))
            .and_then(|reply| {
                let text = String::from_utf8(reply.stdout).ok()?;
                match text.split_whitespace().next()? {
                    "absent" => Some(LicenseFile::Absent),
                    digest => crate::files::Digest::from_hex(digest)
                        .ok()
                        .map(|digest| LicenseFile::Sha256(digest.as_str().to_owned())),
                }
            });
        Ok(Observed {
            file,
            running,
            ready,
        })
    }
}
