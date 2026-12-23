// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The install of a file object through the shell of the same device, and its
//! removal through tmsh.

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::tmsh::{self, Setting};
use bigip_object::ObjectRef;
use bigip_planner::baseline::file_objects::{
    Checksum, FileKind, FileObject, FileStep, Observed, RecordType,
};
use bigip_planner::baseline::step::incomplete;
use bigip_secrets::zeroize::{Zeroize as _, Zeroizing};
use bigip_transport::{ShellRequest, TmshCarrier, TmshRequest};

use super::TmshCodec;
use super::device_step::{NativeStep, redacted};
use crate::baseline::{file_objects, license};
use crate::port::Step;

const DAMAGED: i32 = 4;
const REFUSED: i32 = 5;

/// The script of an install. The content comes on standard input, and goes in
/// a folder that only this account can open. tmsh runs only if the whole
/// content arrived. The one output is the message ID of a refusal, because the
/// text of the device can hold a part of the content.
fn script(object: &FileObject, sha256: &str, record_type: Option<RecordType>) -> String {
    let record_type =
        record_type.map_or_else(String::new, |known| format!(" type {}", known.as_str()));
    // tmsh gives the same status for a refusal and for a lost connection to
    // mcpd, so only the text shows that the device answered.
    format!(
        "umask 077; dir=$(mktemp -d /shared/tmp/bigip-control.XXXXXXXX) || exit {DAMAGED}; \
         trap 'rm -rf \"$dir\"' EXIT; \
         cat > \"$dir/content\" && printf '%s  %s\\n' {sha256} \"$dir/content\" | sha256sum -c --status || exit {DAMAGED}; \
         tmsh create /sys file {} {}{record_type} source-path \"file:$dir/content\" > \"$dir/reply\" 2>&1 < /dev/null && exit 0; \
         grep -Eom1 '^[0-9a-f]{{8}}:[0-9]+: ' \"$dir/reply\" && exit {REFUSED}; \
         grep -q '^Syntax Error' \"$dir/reply\" && exit {REFUSED}; exit 1",
        object.kind.as_str(),
        object.name
    )
}

fn one<'a>(rows: &'a [Setting], key: &str) -> Option<&'a str> {
    let mut found = rows.iter().filter(|row| row.key == key);
    let value = found.next()?.value.trim();
    found.next().is_none().then_some(value)
}

/// Reads `SHA1:size:digest`.
fn checksum(text: &str) -> Option<Checksum> {
    let (size, sha1) = text.strip_prefix("SHA1:")?.split_once(':')?;
    let known = sha1.len() == 40 && sha1.bytes().all(|byte| byte.is_ascii_hexdigit());
    known.then_some(Checksum {
        sha1: sha1.to_ascii_lowercase(),
        size: size.parse().ok()?,
    })
}

fn parse(object: &FileObject, text: &str) -> Result<Observed, Problem> {
    let (stanzas, complete) = tmsh::stanzas(text);
    let [stanza] = stanzas.as_slice() else {
        return Err(incomplete("the file object needs one native stanza"));
    };
    let header = tmsh::words(&stanza.header);
    if !complete
        || !matches!(header.as_slice(), [module, file, kind, found]
            if module == "sys" && file == "file" && kind == object.kind.as_str()
                && found.trim_start_matches('/') == &object.name[1..])
    {
        return Err(incomplete(
            "the file object has an incomplete or unexpected stanza",
        ));
    }
    let rows = tmsh::settings(&stanza.body);
    Ok(Observed::Present {
        checksum: one(&rows, "checksum").and_then(checksum),
        record_type: (object.kind == FileKind::DataGroup)
            .then(|| one(&rows, "type").and_then(RecordType::parse))
            .flatten(),
        owned: one(&rows, "app-service").map(|owner| owner != "none"),
    })
}

impl NativeStep for FileStep {
    const NAME: &'static str = "file-object";

    fn operation(&self) -> String {
        let action = match self {
            Self::Install { .. } => "install",
            Self::Remove { .. } => "remove",
        };
        format!("{action}-{}", self.object().kind.as_str())
    }

    fn footprint(&self) -> String {
        let object = self.object();
        format!("device.file.{}.{}", object.kind.as_str(), object.name)
    }

    fn native(&self, _before: &Observed) -> Result<Step, Problem> {
        Ok(match self {
            Self::Install {
                object,
                content,
                sha256,
                record_type,
                ..
            } => Step::Shell {
                command: script(object, sha256, *record_type),
                input: Some(format!("<secret {content}>")),
            },
            Self::Remove { object, .. } => Step::Tmsh {
                command: format!("delete /sys file {} {}", object.kind.as_str(), object.name),
            },
        })
    }

    fn secret<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
    ) -> Result<Option<Zeroizing<String>>, Problem> {
        let Self::Install {
            content,
            sha256,
            checksum,
            ..
        } = self
        else {
            return Ok(None);
        };
        if codec.shell.is_none() {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "the install of a file needs a shell of the same device beside its tmsh driver",
            )
            .delivered(Delivery::NotSent));
        }
        let value = codec.step_secret(content)?;
        if license::sha256(&value) == *sha256 && file_objects::checksum(&value) == *checksum {
            return Ok(Some(value));
        }
        Err(Problem::new(
            Class::Stale,
            "bigip.file.digest",
            format!("the value for {content} is not the one that was reviewed"),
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
        let command = match self.native(before)? {
            Step::Tmsh { command } => return codec.send_step(call, command),
            Step::Shell { command, .. } => command,
            _ => return Err(incomplete("the file step has no native command")),
        };
        let (Some(shell), Some(content)) = (codec.shell.as_ref(), secret) else {
            return Err(incomplete("the file step has no resolved content"));
        };
        let mut request = ShellRequest::new(&command).input(content.as_bytes().to_vec());
        request.secret = true;
        let reply = shell.0.run(call, &request);
        request.input.zeroize();
        let reply = reply.map_err(redacted)?;
        match reply.exit {
            Some(0) => Ok(()),
            Some(DAMAGED) => Err(Problem::new(
                Class::Integrity,
                "bigip.file.digest",
                "the device did not store the whole content, so it did not import the file",
            )
            .delivered(Delivery::Answered)),
            Some(REFUSED) => {
                let mut problem = Problem::new(
                    Class::Refused,
                    "bigip.tmsh.error",
                    "the device refused the file; its text is not shown, because it can hold a part of the content",
                )
                .delivered(Delivery::Answered);
                problem.native.message_id = std::str::from_utf8(&reply.stdout)
                    .ok()
                    .and_then(|text| text.split(':').next())
                    .filter(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                    .map(str::to_owned);
                Err(problem)
            }
            _ => Err(Problem::new(
                Class::Unavailable,
                "bigip.commit.unknown",
                "the install of the file did not report success",
            )
            .delivered(Delivery::MaybeDelivered)),
        }
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        let object = FileObject::from_key(key).ok_or_else(|| incomplete("unknown file object"))?;
        let request = TmshRequest {
            command: Some(format!(
                "cd / ; list /sys file {} {} all-properties",
                object.kind.as_str(),
                bigip_conf_tree::objects::quote(&object.name)
            )),
            input: None,
            secret: false,
        };
        match codec
            .driver
            .run(call, &request, crate::steps::TMSH_READ.class)
        {
            Ok(reply) => parse(&object, &reply.stdout),
            Err(problem) if problem.class == Class::NotFound => {
                codec.covers_folder_of(call, &object.name)?;
                Ok(Observed::Absent)
            }
            Err(problem) => Err(problem),
        }
    }
}
