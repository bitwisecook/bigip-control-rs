// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the archive driver. An archive is read-only.

use std::sync::Arc;

use bigip_call::{Call, Class, Problem};
use bigip_driver_archive::{ConfigSet, Format, PassphraseProvider};
use bigip_object::Input;
use bigip_transport::ByteSource;

use crate::{Batch, DeviceIdentity, Reach, ReadPlan, Source};

/// The archive codec over one byte source.
pub struct ArchiveCodec {
    bytes: Arc<dyn ByteSource>,
    format: Option<Format>,
    passphrase: Option<String>,
}

impl std::fmt::Debug for ArchiveCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCodec")
            .field("source", &self.bytes.name())
            .field("format", &self.format)
            .field("passphrase", &self.passphrase.is_some())
            .finish()
    }
}

impl ArchiveCodec {
    /// A codec over the bytes of an archive.
    pub fn new(bytes: Arc<dyn ByteSource>) -> Self {
        Self {
            bytes,
            format: None,
            passphrase: None,
        }
    }

    /// The format that the caller expects. Without it, the driver finds it.
    #[must_use]
    pub fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// The passphrase of an encrypted UCS.
    #[must_use]
    pub fn passphrase(mut self, passphrase: &str) -> Self {
        self.passphrase = Some(passphrase.to_owned());
        self
    }
}

impl Source for ArchiveCodec {
    fn identity(&self, _call: &Call) -> Result<DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.archive.identity",
            "an archive has no live identity",
        ))
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let passphrase = self.passphrase.clone();
        let give = move || Ok(passphrase.clone().unwrap_or_default());
        let open = bigip_driver_archive::Open {
            format: self.format,
            passphrase: self
                .passphrase
                .is_some()
                .then_some(&give as &PassphraseProvider<'_>),
        };
        let opened = bigip_driver_archive::open(call, self.bytes.as_ref(), open)?;
        Ok(read_set(&opened.set, plan))
    }
}

/// An archive that the caller has opened already.
#[derive(Debug)]
pub struct OpenedArchive(pub ConfigSet);

impl Source for OpenedArchive {
    fn identity(&self, _call: &Call) -> Result<DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.archive.identity",
            "an archive has no live identity",
        ))
    }

    fn read(&self, _call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        Ok(read_set(&self.0, plan))
    }
}

fn read_set(set: &ConfigSet, plan: &ReadPlan) -> Batch {
    // The text holds every object of the configuration, so a read of kinds
    // gives all of them, and the links between them.
    let mut plan = plan.clone();
    if !plan.kinds.is_empty() {
        plan.kinds = crate::schema()
            .kinds()
            .map(|known| known.kind.clone())
            .collect();
    }
    // A short name in the file of a partition is in that partition.
    let folders: Vec<_> = set
        .config()
        .map(|file| format!("/{}", file.partition))
        .collect();
    let files: Vec<_> = set
        .config()
        .zip(&folders)
        .filter_map(|(file, folder)| {
            Some(crate::codec::tmsh::TextFile {
                text: file.text()?,
                folder,
                path: (set.format != Format::Scf).then_some(file.path.as_str()),
            })
        })
        .collect();
    let mut batch = crate::codec::tmsh::read_files(&files, &plan, "archive");
    // A saved configuration does not have the fields that the device sets.
    // The archive gives the facts of a certificate from its file.
    #[cfg(feature = "certificates")]
    let certificates = bigip_driver_archive::certificates::files(set);
    for native in &mut batch.inputs {
        not_given(&mut native.input);
        #[cfg(feature = "certificates")]
        certificate::fill(&mut native.input, &certificates);
    }
    batch.reach = match set.format {
        _ if plan.kinds.is_empty() => Reach::Kinds,
        Format::Ucs => Reach::Archive,
        _ => Reach::Text,
    };
    batch
}

/// Marks each field that the device sets and the text does not give, in an
/// object and in its parts.
fn not_given(input: &mut Input) {
    if let Some(known) = crate::schema().get(&input.kind) {
        for field in known.fields.iter().filter(|field| field.device) {
            let name = &*field.name;
            let given = input.words.contains_key(name)
                || input.lists.contains_key(name)
                || input.collections.contains_key(name);
            if !given {
                input.not_given.insert(name.into());
            }
        }
    }
    input.parts.iter_mut().for_each(not_given);
}

/// The fields of a certificate file, from the file in the archive.
#[cfg(feature = "certificates")]
mod certificate {
    use std::collections::BTreeMap;

    use bigip_driver_archive::certificates::{Facts, last_parts, read};
    use bigip_object::{Input, Kind};

    /// The fields of the facts of one certificate.
    const FIELDS: [&str; 7] = [
        "subject",
        "issuer",
        "expiration-date",
        "key-type",
        "certificate-key-size",
        "certificate-key-curve-name",
        "fingerprint",
    ];

    /// Fills the facts of the first certificate of the file, and a part for
    /// each certificate of a bundle, as REST gives them. A file that the
    /// archive does not have, or cannot read, leaves the facts unread.
    pub(super) fn fill(input: &mut Input, files: &BTreeMap<String, Vec<u8>>) {
        let kind = Kind::new("sys/file/ssl-cert");
        if input.kind != kind {
            return;
        }
        let file = ["cache-path", "system-path"]
            .iter()
            .filter_map(|field| input.words.get(*field))
            .find_map(|path| files.get(&last_parts(path)?));
        let Some(Ok(found)) = file.map(|file| read(file)) else {
            return;
        };
        let name = input.name.clone().unwrap_or_default();
        write(input, &found[0]);
        // REST names each certificate of a bundle after the file, from 0. It
        // gives an empty list for a file with one certificate.
        input.collections.insert("bundle-certificates".into(), 1);
        input.not_given.remove("bundle-certificates");
        if found.len() > 1 {
            for (position, facts) in found.iter().enumerate() {
                let mut part = Input::new(
                    Kind::new("sys/file/ssl-cert/bundle-certificates"),
                    &format!("{name}.{position}"),
                );
                write(&mut part, facts);
                input.parts.push(part);
            }
        }
    }

    fn write(input: &mut Input, facts: &Facts) {
        let values = [
            facts.subject.clone(),
            facts.issuer.clone(),
            facts.expires.to_string(),
            facts.key_type.clone(),
            facts.key_size.to_string(),
            facts.curve.clone(),
            facts.fingerprint.clone(),
        ];
        for (field, value) in FIELDS.into_iter().zip(values) {
            input.not_given.remove(field);
            input.words.insert(field.into(), value.into());
        }
    }
}
