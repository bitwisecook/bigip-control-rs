// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The export of a configuration without encryption.
//!
//! From a device in FIPS mode or Common Criteria mode, the SDK gives out no
//! UCS or SCF without encryption, over any carrier. If it cannot read the
//! mode, it refuses too. Only [`Permit::unencrypted_export`] and
//! [`Transfer::permit_unencrypted_export`](super::Transfer::permit_unencrypted_export)
//! turn this off, and the result then says so.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::tmsh;
use bigip_driver_tmsh::TmshDriver;
use bigip_transport::{ShellReply, TmshCarrier, TmshRequest};

/// What the caller permits for one artefact. Nothing is permitted by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permit {
    /// A UCS saves the running configuration of all partitions first.
    pub save: bool,
    /// The export of a UCS or an SCF without encryption from a device in FIPS
    /// mode or Common Criteria mode, or whose mode the SDK cannot read. It also
    /// permits the save while the db variable `security.configexport` is
    /// `false`.
    pub unencrypted_export: bool,
}

/// Permits only the save, or nothing.
impl From<bool> for Permit {
    fn from(save: bool) -> Self {
        Self {
            save,
            ..Self::default()
        }
    }
}

/// The warning on an artefact that only the permission made possible.
pub(super) const USED: &str = "permit_unencrypted_export was used: this file is not encrypted, and the SDK refuses it without the permission";

/// The db variable of the export rule of the device itself.
pub(super) const EXPORT: &str = "security.configexport";

/// The db variables of the modes, and the name of each mode.
pub(super) const MODES: [(&str, &str); 2] = [
    ("security.fips140.compliance", "FIPS mode"),
    ("security.commoncriteria", "Common Criteria mode"),
];

/// The tmsh command that reads a db variable.
pub(super) fn list(variable: &str) -> String {
    format!("list sys db {variable} value")
}

/// The value in the output of [`list`]. Empty if there is none.
pub(super) fn value(text: &str) -> String {
    let (stanzas, _) = tmsh::stanzas(text);
    stanzas
        .iter()
        .flat_map(|stanza| tmsh::settings(&stanza.body))
        .find(|row| row.key == "value")
        .map_or_default(|row| row.value.trim().trim_matches('"').to_owned())
}

/// The value of a db variable through tmsh. `None` on a version without it.
pub(super) fn tmsh_value<C: TmshCarrier>(
    call: &Call,
    driver: &TmshDriver<C>,
    variable: &str,
) -> Result<Option<String>, Problem> {
    let request = TmshRequest {
        command: Some(list(variable)),
        input: None,
        secret: false,
    };
    match driver.run(call, &request, crate::steps::TMSH_READ.class) {
        Ok(reply) => Ok(Some(value(&reply.stdout))),
        Err(problem) if problem.class == Class::NotFound => Ok(None),
        Err(problem) => Err(problem),
    }
}

/// The value in the reply of a device shell to [`list`]. `None` on a version
/// without the variable.
pub(super) fn shell_value(reply: &ShellReply) -> Option<String> {
    const ABSENT: &str = "01020036:3:";
    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
    let (out, error) = (text(&reply.stdout), text(&reply.stderr));
    if reply.exit != Some(0) && (out.contains(ABSENT) || error.contains(ABSENT)) {
        return None;
    }
    Some(value(&out))
}

/// Why the device does not give out a configuration without encryption.
/// `None` when each variable is `false` or absent.
pub(super) fn reason(mode: &str, value: Option<&str>) -> Option<String> {
    match value {
        None | Some("false") => None,
        Some("true") => Some(format!("the device is in {mode}")),
        Some(_) => Some(format!("the SDK cannot read if the device is in {mode}")),
    }
}

/// Refuses while the device is in one of the modes, or if `read` cannot tell.
pub(super) fn check(read: impl Fn(&str) -> Result<Option<String>, Problem>) -> Result<(), Problem> {
    for (variable, mode) in MODES {
        let (reason, cause) = match read(variable) {
            Ok(value) => (reason(mode, value.as_deref()), None),
            Err(cause) => (reason(mode, Some("")), Some(cause)),
        };
        let Some(reason) = reason else {
            continue;
        };
        let mut problem = refusal(&reason);
        if let Some(cause) = cause {
            problem = problem.caused_by(cause);
        }
        return Err(problem);
    }
    Ok(())
}

pub(super) fn refusal(reason: &str) -> Problem {
    super::never(
        Problem::new(
            Class::Denied,
            "bigip.artefact.unencrypted",
            format!(
                "{reason}, so the SDK exports no UCS or SCF without encryption; use a UCS with a passphrase, or set permit_unencrypted_export"
            ),
        )
        .delivered(Delivery::NotSent),
    )
}

/// Whether the text of a failed save is about the export rule of the device.
/// Any other failure must not point to the db variable.
pub(super) fn is_about_export(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("export") || text.contains("encrypt")
}

/// The bytes that [`is_encrypted`] needs. They have the first line of the data
/// after the header lines of a text form.
pub(super) const START: usize = 512;

/// Whether the start of a UCS is the start of an `OpenPGP` message with a
/// passphrase. BIG-IP writes the text form, and `gpg` can write the bytes.
pub(super) fn is_encrypted(start: &[u8]) -> bool {
    // The packet of a session key from a passphrase, in the old and new form.
    let is_packet = |bytes: &[u8]| matches!(bytes.first(), Some(0x8c | 0xc3));
    if is_packet(start) {
        return true;
    }
    let text = String::from_utf8_lossy(start);
    let mut lines = text.lines().map(str::trim_end);
    if lines.next() != Some("-----BEGIN PGP MESSAGE-----") {
        return false;
    }
    // An empty line ends the header lines.
    let data = lines.skip_while(|line| !line.is_empty()).nth(1);
    data.and_then(|line| line.get(..4))
        .and_then(|word| STANDARD.decode(word).ok())
        .is_some_and(|bytes| is_packet(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_text_about_the_export_points_to_the_variable() {
        assert!(is_about_export("The file is not allowed for export."));
        assert!(!is_about_export(
            "policy_versions/203/6.plc does not exist\nOperation aborted."
        ));
    }

    #[test]
    fn only_a_message_with_a_passphrase_is_encrypted() {
        let armor = |data: &str| format!("-----BEGIN PGP MESSAGE-----\n{data}");
        for good in [
            armor("Version: GnuPG v2.0.22 (GNU/Linux)\n\njA0EBwMC5F0\n"),
            armor("\njA0EBwMC5F0\n"),
            armor("\r\nwy4ECQMI\r\n"),
        ] {
            assert!(is_encrypted(good.as_bytes()), "{good}");
        }
        assert!(is_encrypted(&[0x8c, 0x0d, 0x04]));
        assert!(is_encrypted(&[0xc3, 0x0d, 0x04]));
        for bad in [
            // A message that is only compressed, or signed.
            armor("\nowGbwMvMwMH4\n"),
            armor("Version: GnuPG v2\n"),
            "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\njA0EBwMC\n".into(),
            "-----BEGIN CERTIFICATE-----\njA0EBwMC\n".into(),
            "#TMSH-VERSION: 21.1.0.4\n".into(),
            String::new(),
        ] {
            assert!(!is_encrypted(bad.as_bytes()), "{bad}");
        }
        assert!(!is_encrypted(&[0x1f, 0x8b, 0x08]));
    }
}
