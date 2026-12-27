// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Artefacts: a UCS, an SCF, a qkview and a packet capture. Each operation
//! returns a reference to the file, its size and its digest. A second
//! operation gets it back, removes it, or opens it as a source.

use std::sync::Arc;
use std::time::Duration;

use bigip_call::secret::SecretToken;
use bigip_call::{Advice, Call, Class, Delivery, Problem, RetryClass};
use bigip_driver_tmsh::TmshDriver;
use bigip_secrets::SecretResolver;
use bigip_transport::TmshCarrier;

use super::{Area, DeviceFile, Digest, Fetched, FileError, FileName, Permit, Transfer, export};
use crate::access::Access;

/// An artefact to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Artefact {
    /// A UCS archive, with `save sys ucs`. The name ends in `.ucs`.
    Ucs {
        /// The file name.
        name: FileName,
        /// The passphrase, as a secret reference.
        passphrase: Option<SecretToken>,
    },
    /// A single configuration file, with `save sys config file`.
    Scf {
        /// The file name.
        name: FileName,
        /// Not supported: with a passphrase, the operation is refused before
        /// anything is sent. Use the UCS.
        passphrase: Option<SecretToken>,
    },
    /// A qkview, with `run util qkview`.
    Qkview {
        /// The file name.
        name: FileName,
    },
    /// A packet capture, with `run util tcpdump`. A count, a size and a
    /// time limit are necessary.
    Capture {
        /// The file name.
        name: FileName,
        /// The interface, such as `0.0`.
        interface: Box<str>,
        /// The most packets.
        count: u32,
        /// The most bytes of each packet.
        snaplen: u32,
        /// The most seconds.
        seconds: u32,
        /// A filter expression, such as `host 192.0.2.5 and port 443`.
        filter: Option<Box<str>>,
    },
}

/// The time to make or get an artefact, for a call with no deadline. A UCS can
/// take longer than the limit of one exchange.
pub(super) const LIMIT: Duration = Duration::from_hours(1);

/// The limit of one exchange while the device makes an artefact.
pub(super) const EXCHANGE: Duration = Duration::from_mins(10);

/// What an artefact operation does, before it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The utility of the role that it needs.
    pub utility: &'static str,
    /// The area of the file.
    pub area: Area,
    /// The command, without the passphrase.
    pub command: String,
    /// The passphrase, which goes only in the input.
    pub passphrase: Option<SecretToken>,
    /// Whether it saves the running configuration first, with the unsaved
    /// changes of all partitions. `qualify` treats it as a save.
    pub saves: bool,
}

/// A reference to an artefact on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtefactRef {
    /// The file.
    pub file: DeviceFile,
    /// Its size.
    pub size: u64,
    /// Its digest.
    pub digest: Digest,
    /// Lines that the device wrote while it made the file, and that the SDK
    /// does not know. The file is there and has this digest. A line of the SDK
    /// says that `permit_unencrypted_export` was used.
    pub warnings: Vec<String>,
    /// The file is not encrypted, and only `permit_unencrypted_export` made it
    /// possible. [`fetch`] then gets this file with no further permission.
    pub unencrypted_export: bool,
}

fn invalid(code: &str, message: String) -> Problem {
    let mut problem = Problem::new(Class::Invalid, code, message);
    problem.retry = Advice::Never;
    problem
}

fn filter_word(filter: &str) -> Result<String, Problem> {
    // tcpdump would read a word with a hyphen in front as an option.
    let good = filter.len() <= 256
        && !filter.split(' ').any(|word| word.starts_with('-'))
        && filter
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" .:/-_".contains(&b));
    if good {
        Ok(format!("\"{filter}\""))
    } else {
        Err(invalid(
            "bigip.artefact.filter",
            "a capture filter has only letters, digits, spaces and . : / - _, and no word begins with -".into(),
        ))
    }
}

fn interface_word(interface: &str) -> Result<&str, Problem> {
    let good = interface.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/')
        && interface
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b));
    good.then_some(interface).ok_or_else(|| {
        invalid(
            "bigip.artefact.filter",
            "the interface of a capture has only letters, digits and . : / - _, and does not begin with -".into(),
        )
    })
}

impl Artefact {
    /// What the operation does.
    ///
    /// # Errors
    /// `invalid` for a UCS name without `.ucs`, an SCF with a passphrase, a
    /// capture without its limits, or a filter with other characters.
    pub fn plan(&self) -> Result<Plan, Problem> {
        let shared = Area::new("shared-tmp");
        Ok(match self {
            Self::Ucs { name, passphrase } => {
                if std::path::Path::new(name.as_str())
                    .extension()
                    .is_none_or(|e| e != "ucs")
                {
                    return Err(invalid(
                        "bigip.artefact.name",
                        "the name of a UCS ends in .ucs".into(),
                    ));
                }
                Plan {
                    utility: "ucs",
                    area: Area::new("ucs"),
                    command: format!("save sys ucs /var/local/ucs/{}", name.as_str()),
                    passphrase: passphrase.clone(),
                    saves: true,
                }
            }
            Self::Scf {
                passphrase: Some(_),
                ..
            } => {
                return Err(invalid(
                    "bigip.artefact.passphrase",
                    "an SCF is not supported with a passphrase; use the UCS".into(),
                ));
            }
            Self::Scf { name, .. } => Plan {
                utility: "scf",
                area: Area::new("scf"),
                command: format!("save sys config file {} no-passphrase", name.as_str()),
                passphrase: None,
                saves: false,
            },
            Self::Qkview { name } => Plan {
                utility: "qkview",
                area: shared,
                command: format!("run util qkview -f /shared/tmp/{}", name.as_str()),
                passphrase: None,
                saves: false,
            },
            Self::Capture {
                name,
                interface,
                count,
                snaplen,
                seconds,
                filter,
            } => {
                if *count == 0 || *snaplen == 0 || *seconds == 0 {
                    return Err(invalid(
                        "bigip.artefact.limits",
                        "a capture needs a count, a size and a time limit".into(),
                    ));
                }
                let mut command = format!(
                    "run util tcpdump -i {} -c {count} -s {snaplen} -G {seconds} -W 1 -w /shared/tmp/{}",
                    interface_word(interface)?,
                    name.as_str()
                );
                if let Some(filter) = filter {
                    command.push(' ');
                    command.push_str(&filter_word(filter)?);
                }
                Plan {
                    utility: "tcpdump",
                    area: shared,
                    command,
                    passphrase: None,
                    saves: false,
                }
            }
        })
    }

    /// The names that `save sys config file` can give the archive of the files
    /// of the configuration, which it writes beside the text.
    fn beside(&self) -> Vec<String> {
        let Self::Scf { name, .. } = self else {
            return Vec::new();
        };
        let name = name.as_str();
        let stem = name.strip_suffix(".scf").unwrap_or(name);
        [stem, &format!("{stem}.scf")]
            .map(|name| format!("/var/local/scf/{name}.tar"))
            .into()
    }

    /// Whether the device can forbid the export of this file: an archive of
    /// the configuration without a passphrase.
    const fn is_open_configuration(&self) -> bool {
        matches!(
            self,
            Self::Ucs {
                passphrase: None,
                ..
            } | Self::Scf { .. }
        )
    }

    fn name(&self) -> &FileName {
        match self {
            Self::Ucs { name, .. }
            | Self::Scf { name, .. }
            | Self::Qkview { name }
            | Self::Capture { name, .. } => name,
        }
    }
}

/// Makes an artefact through tmsh, and gives its reference.
///
/// A UCS saves the running configuration first, so it runs only with
/// [`Permit::save`]. tmsh writes an archive beside an SCF, which can be large and
/// has no passphrase. It is removed through the device shell. After a refusal,
/// each new file is removed too. A capture requires a positive output-path
/// absence check and leaves a possible partial file for reconciliation on failure.
///
/// An encrypted UCS leaves a socket of `gpg-agent` in the home folder of the
/// account. If it was not there before, it is removed through the device shell,
/// because it stops later UCS saves over REST. Without a shell it stays.
///
/// # Errors
/// `denied`, code `bigip.artefact.passphrase`, for a UCS or an SCF without a
/// passphrase on a device that does not permit its export; `denied`, code
/// `bigip.artefact.unencrypted`, for the same files on a device in FIPS mode or
/// Common Criteria mode without [`Permit::unencrypted_export`]; `invalid`, with the
/// same code, for an SCF with a passphrase; `conflict`, code
/// `bigip.artefact.exists`, when tmsh would write over an archive beside an SCF;
/// `denied`, code `bigip.access.utility`, when no role of the account can
/// run the utility; `denied`, code `bigip.artefact.save`, for a save without
/// [`Permit::save`]; the refusal of tmsh; a problem of the file transfer.
pub fn make(
    call: &Call,
    artefact: &Artefact,
    tmsh: Arc<dyn TmshCarrier>,
    transfer: &Transfer,
    access: &Access,
    resolver: Option<&dyn SecretResolver>,
    permit: impl Into<Permit>,
) -> Result<ArtefactRef, Problem> {
    let call = &call.or_within(LIMIT).long_exchange(EXCHANGE);
    let permit = permit.into();
    let mut exports = false;
    let mut forbidden = false;
    let made = make_with(call, artefact, transfer, access, permit, |plan| {
        let driver = TmshDriver::new(tmsh).with_classifier(crate::classify);
        if artefact.is_open_configuration() {
            let checked = export::check(|variable| export::tmsh_value(call, &driver, variable));
            if permit.unencrypted_export {
                forbidden = forbids_export(call, &driver)?;
                exports = forbidden || checked.is_err();
            } else {
                checked?;
                if forbids_export(call, &driver)? {
                    return Err(export_forbidden());
                }
            }
        }
        let socket = plan
            .passphrase
            .as_ref()
            .and_then(|_| super::agent_socket(&access.account.name))
            .filter(|socket| is_absent(transfer, call, socket));
        let saved = save_tmsh(call, &driver, resolver, plan);
        // After a lost reply, the save can still use its agent.
        let ended = match &saved {
            Ok(_) => true,
            Err(problem) => problem.delivery == Delivery::Answered,
        };
        let left = socket.filter(|socket| {
            ended
                && transfer
                    .discard(call, std::slice::from_ref(socket))
                    .is_err()
        });
        let mut warnings = saved?;
        warnings.extend(left.map(|socket| {
            format!("{socket} can still be on the device, where it stops later UCS saves over REST; remove it")
        }));
        Ok(((), warnings))
    });
    let (mut made, ()) = made.map_err(|mut problem| {
        let text = problem.native.text.as_deref().unwrap_or_default();
        if forbidden && problem.delivery == Delivery::Answered && export::is_about_export(text) {
            problem.message.push_str("; the db variable security.configexport of the device is false, and the SDK does not change it");
        }
        problem
    })?;
    made.unencrypted_export = exports;
    if exports {
        made.warnings.push(export::USED.into());
    }
    Ok(made)
}

pub(super) fn make_with<T>(
    call: &Call,
    artefact: &Artefact,
    transfer: &Transfer,
    access: &Access,
    permit: Permit,
    save: impl FnOnce(&Plan) -> Result<(T, Vec<String>), Problem>,
) -> Result<(ArtefactRef, T), Problem> {
    let call = &call.or_within(LIMIT).long_exchange(EXCHANGE);
    let plan = artefact.plan()?;
    if !access.grants.utility(plan.utility) {
        let mut problem = Problem::new(
            Class::Denied,
            "bigip.access.utility",
            format!(
                "the roles of {} cannot run {}: it needs an administrator",
                access.account.name, plan.utility
            ),
        );
        problem.retry = Advice::Never;
        return Err(problem);
    }
    if plan.saves && !permit.save {
        return Err(super::never(Problem::new(
            Class::Denied,
            "bigip.artefact.save",
            "a UCS saves the running configuration of all partitions first; permit the save to make one",
        )));
    }
    let file = transfer.file(&plan.area, artefact.name())?;
    let capture = matches!(artefact, Artefact::Capture { .. });
    if capture {
        transfer.require_new_capture(call, &file)?;
    }
    if transfer.area(&plan.area)?.read.is_empty() {
        return Err(super::no_carrier(&file, "read"));
    }
    let beside = artefact.beside();
    let archive = file.path.to_string();
    let every: Vec<String> = beside.iter().chain([&archive]).cloned().collect();
    // None without a shell, which can neither look nor remove.
    let absent = if capture {
        Some(every)
    } else {
        transfer.absent(call, &every)?
    };
    if let Some(absent) = &absent
        && let Some(path) = beside.iter().find(|path| !absent.contains(path))
    {
        return Err(super::never(
            Problem::new(
                Class::Conflict,
                "bigip.artefact.exists",
                format!("{path} exists, and the device would write over it; use another name"),
            )
            .target(path.as_str()),
        ));
    }
    let new = absent.unwrap_or_default();
    let earlier = if new.contains(&archive) {
        None
    } else {
        transfer
            .describe_with(call, &file, permit.unencrypted_export)
            .ok()
    };
    let refused = |problem: Problem| {
        // After a lost reply, the device can still write the file.
        if !capture && problem.delivery == Delivery::Answered && problem.class != Class::Integrity {
            clear(transfer, call, &new, problem)
        } else {
            problem
        }
    };
    let (evidence, warnings) = save(&plan).map_err(refused)?;
    let made: Vec<String> = new
        .iter()
        .filter(|path| **path != archive)
        .cloned()
        .collect();
    transfer.discard(call, &made)?;
    let gone = !warnings.is_empty()
        && transfer
            .absent(call, std::slice::from_ref(&archive))?
            .is_some_and(|absent| !absent.is_empty());
    let found = transfer.describe_with(call, &file, permit.unencrypted_export);
    // tmsh input ends with 0 for a refusal too, so only a new file shows that
    // text which is not known was not a refusal.
    let unchanged = matches!((&found, &earlier), (Ok(now), Some(before)) if now == before);
    if !warnings.is_empty() && (gone || unchanged) {
        let mut problem = Problem::new(
            Class::Refused,
            "bigip.tmsh.error",
            "the device wrote text and made no new file",
        )
        .delivered(Delivery::Answered);
        problem.native.text = Some(warnings.join("\n"));
        return Err(if capture {
            problem
        } else {
            clear(transfer, call, &new, problem)
        });
    }
    let (size, digest) = found.map_err(|cause| {
        super::never(
            Problem::new(
                Class::Integrity,
                "bigip.read.failed",
                "the device accepted the artefact command, but the resulting file could not be verified",
            )
            .target(file.path.as_ref())
            .delivered(Delivery::Answered)
            .caused_by(cause),
        )
    })?;
    let made = ArtefactRef {
        file,
        size,
        digest,
        warnings,
        unencrypted_export: false,
    };
    Ok((made, evidence))
}

/// Whether the device shell says that there is no such file. False without a
/// shell.
fn is_absent(transfer: &Transfer, call: &Call, path: &String) -> bool {
    matches!(
        transfer.absent(call, std::slice::from_ref(path)),
        Ok(Some(absent)) if !absent.is_empty()
    )
}

/// Removes the new files of a refused command.
fn clear(transfer: &Transfer, call: &Call, new: &[String], mut problem: Problem) -> Problem {
    if transfer.discard(call, new).is_err() {
        problem.message = format!(
            "{}; {} can still be on the device and needs a clean-up",
            problem.message,
            new.join(" or ")
        );
    }
    problem
}

/// Lines that say nothing about the archive. An encrypted save starts
/// `gpg-agent`, which leaves a socket in the home folder of the account.
fn is_known(line: &str) -> bool {
    bigip_driver_tmsh::only_warnings(line)
        || (line.starts_with("tar: ")
            && line.contains("/.gnupg/S.gpg-agent")
            && line.ends_with(": socket ignored"))
}

/// Whether the db variable `security.configexport` is `false`. The SDK then
/// exports no archive without a passphrase.
fn forbids_export<C: TmshCarrier>(call: &Call, driver: &TmshDriver<C>) -> Result<bool, Problem> {
    // A version without the variable does not have the rule.
    let value = export::tmsh_value(call, driver, export::EXPORT)?;
    Ok(value.as_deref() == Some("false"))
}

fn export_forbidden() -> Problem {
    super::never(
        Problem::new(
            Class::Denied,
            "bigip.artefact.passphrase",
            "the db variable security.configexport is false, so the SDK exports no UCS or SCF without a passphrase; use a UCS with a passphrase, or set permit_unencrypted_export",
        )
        .delivered(Delivery::NotSent),
    )
}

/// Sends the command, and gives the lines of its error output.
fn save_tmsh<C: TmshCarrier>(
    call: &Call,
    driver: &TmshDriver<C>,
    resolver: Option<&dyn SecretResolver>,
    plan: &Plan,
) -> Result<Vec<String>, Problem> {
    let mut line = plan.command.clone();
    let secret = match &plan.passphrase {
        Some(token) => {
            let resolver = resolver.ok_or_else(|| {
                invalid(
                    "bigip.secret.resolver",
                    "a passphrase needs a resolver of secrets".into(),
                )
            })?;
            let value = bigip_secrets::resolve(resolver, token)
                .map_err(|error| invalid("bigip.secret.resolve", error.to_string()))?;
            let text = value.reveal_text().map_err(|_| {
                invalid("bigip.secret.resolve", "the passphrase is not text".into())
            })?;
            let word = bigip_secrets::ucs_passphrase(text).ok_or_else(|| {
                invalid(
                    "bigip.artefact.passphrase",
                    bigip_secrets::UCS_PASSPHRASE.into(),
                )
            })?;
            line.push_str(" passphrase ");
            line.push_str(&word);
            true
        }
        None => false,
    };
    line.push('\n');
    // An artefact is made once: a second try would make a second file.
    match driver.input_of_programs(call, line, secret, RetryClass::Once) {
        Ok(reply) => {
            let lines = reply.stderr.lines().map(str::trim);
            let lines = lines.filter(|line| !line.is_empty() && !is_known(line));
            // Text that is not known can repeat the passphrase.
            Ok(if secret {
                let count = lines.count();
                (count > 0)
                    .then(|| {
                        format!("{count} lines, not shown because the command had a passphrase")
                    })
                    .into_iter()
                    .collect()
            } else {
                lines.map(str::to_owned).collect()
            })
        }
        Err(problem) if secret => Err(crate::codec::tmsh::device_step::redacted(problem)),
        Err(problem) => Err(problem),
    }
}

/// Gets an artefact back, at most `limit` bytes, and checks its digest.
///
/// # Errors
/// As [`FileTransfer::download`](super::FileTransfer::download); `integrity` when the content is not the
/// content of the reference.
pub fn fetch(
    call: &Call,
    transfer: &Transfer,
    artefact: &ArtefactRef,
    limit: u64,
) -> Result<Fetched, FileError> {
    let permit = transfer.permit || artefact.unencrypted_export;
    let call = &call.or_within(LIMIT);
    let fetched = transfer.download_with(call, &artefact.file, limit, permit)?;
    if fetched.digest != artefact.digest {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.file.digest",
            format!("{} changed after it was made", artefact.file.path),
        ));
    }
    Ok(fetched)
}
