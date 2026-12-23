// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Artefacts: a UCS, an SCF, a qkview and a packet capture. Each operation
//! returns a reference to the file, its size and its digest. A second
//! operation gets it back, removes it, or opens it as a source.

use std::sync::Arc;
use std::time::Duration;

use bigip_call::secret::SecretToken;
use bigip_call::{Advice, Call, Class, Delivery, Problem, RetryClass};
use bigip_conf_tree::objects::quote;
use bigip_driver_tmsh::TmshDriver;
use bigip_secrets::SecretResolver;
use bigip_transport::TmshCarrier;

use super::{Area, DeviceFile, Digest, Fetched, FileError, FileName, FileTransfer, Transfer};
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
        /// The passphrase, as a secret reference. Without one, the file has
        /// no passphrase.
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
}

fn invalid(code: &str, message: String) -> Problem {
    let mut problem = Problem::new(Class::Invalid, code, message);
    problem.retry = Advice::Never;
    problem
}

fn filter_word(filter: &str) -> Result<String, Problem> {
    let good = filter.len() <= 256
        && filter
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" .:/-_".contains(&b));
    if good {
        Ok(format!("\"{filter}\""))
    } else {
        Err(invalid(
            "bigip.artefact.filter",
            "a capture filter has only letters, digits, spaces and . : / - _".into(),
        ))
    }
}

impl Artefact {
    /// What the operation does.
    ///
    /// # Errors
    /// `invalid` for a UCS name without `.ucs`, a capture without its
    /// limits, or a filter with other characters.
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
            Self::Scf { name, passphrase } => Plan {
                utility: "scf",
                area: Area::new("scf"),
                command: format!(
                    "save sys config file {}{}",
                    name.as_str(),
                    if passphrase.is_some() {
                        ""
                    } else {
                        " no-passphrase"
                    }
                ),
                passphrase: passphrase.clone(),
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
                    quote(interface),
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
/// `permit_save`. tmsh writes an archive beside an SCF, which can be large. It
/// is removed through the device shell, unless a file had its name before.
///
/// # Errors
/// `denied`, code `bigip.access.utility`, when no role of the account can
/// run the utility; `denied`, code `bigip.artefact.save`, for a save without
/// `permit_save`; the refusal of tmsh; a problem of the file transfer.
pub fn make(
    call: &Call,
    artefact: &Artefact,
    tmsh: Arc<dyn TmshCarrier>,
    transfer: &Transfer,
    access: &Access,
    resolver: Option<&dyn SecretResolver>,
    permit_save: bool,
) -> Result<ArtefactRef, Problem> {
    let call = &call.or_within(LIMIT);
    make_with(call, artefact, transfer, access, permit_save, |plan| {
        save_tmsh(call, tmsh, resolver, plan)
    })
    .map(|(artefact, ())| artefact)
}

pub(super) fn make_with<T>(
    call: &Call,
    artefact: &Artefact,
    transfer: &Transfer,
    access: &Access,
    permit_save: bool,
    save: impl FnOnce(&Plan) -> Result<T, Problem>,
) -> Result<(ArtefactRef, T), Problem> {
    let call = &call.or_within(LIMIT);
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
    if plan.saves && !permit_save {
        let mut problem = Problem::new(
            Class::Denied,
            "bigip.artefact.save",
            "a UCS saves the running configuration of all partitions first; permit the save to make one",
        );
        problem.retry = Advice::Never;
        return Err(problem);
    }
    let file = transfer.file(&plan.area, artefact.name())?;
    if transfer.area(&plan.area)?.read.is_empty() {
        return Err(super::no_carrier(&file, "read"));
    }
    let beside = transfer.absent(call, &artefact.beside())?;
    let evidence = save(&plan)?;
    transfer.discard(call, &beside)?;
    let (size, digest) = transfer.describe(call, &file).map_err(|cause| {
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
    Ok((ArtefactRef { file, size, digest }, evidence))
}

fn save_tmsh(
    call: &Call,
    tmsh: Arc<dyn TmshCarrier>,
    resolver: Option<&dyn SecretResolver>,
    plan: &Plan,
) -> Result<(), Problem> {
    let driver = TmshDriver::new(tmsh).with_classifier(crate::classify);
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
            line.push_str(" passphrase ");
            line.push_str(&quote(text));
            true
        }
        None => false,
    };
    line.push('\n');
    // An artefact is made once: a second try would make a second file.
    match driver.input(call, line, secret, RetryClass::Once) {
        Ok(_) => Ok(()),
        Err(problem) if secret => Err(crate::codec::tmsh::device_step::redacted(problem)),
        Err(problem) => Err(problem),
    }
}

/// Gets an artefact back, at most `limit` bytes, and checks its digest.
///
/// # Errors
/// As [`FileTransfer::download`]; `integrity` when the content is not the
/// content of the reference.
pub fn fetch(
    call: &Call,
    transfer: &Transfer,
    artefact: &ArtefactRef,
    limit: u64,
) -> Result<Fetched, FileError> {
    let fetched = transfer.download(&call.or_within(LIMIT), &artefact.file, limit)?;
    if fetched.digest != artefact.digest {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.file.digest",
            format!("{} changed after it was made", artefact.file.path),
        ));
    }
    Ok(fetched)
}
