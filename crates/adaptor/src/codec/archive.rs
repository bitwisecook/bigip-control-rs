// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the archive driver. An archive is read-only.

use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use bigip_call::secret::{SecretLookup, SecretToken};
use bigip_call::{Call, Class, Problem};
use bigip_driver_archive::{ConfigSet, Format, Limits, PassphraseProvider, UcsError};
use bigip_object::{Input, ObjectId, ObjectRef, View};
use bigip_secrets::{SecretResolver, SecretValue};
use bigip_transport::ByteSource;

use crate::{
    Batch, Bound, DeviceIdentity, Reach, Read, ReadPlan, Source,
    projection::{self, Fields, Options, Projected, Revision},
};

/// The archive codec over one byte source.
///
/// The first read opens the archive, and decrypts it if necessary. The later
/// reads use the files that it holds, so a file that changes on the disk needs
/// a new codec.
pub struct ArchiveCodec {
    bytes: Arc<dyn ByteSource>,
    format: Option<Format>,
    limits: Limits,
    passphrase: Option<Passphrase>,
    opened: Mutex<Option<Arc<ConfigSet>>>,
}

enum Passphrase {
    Value(SecretValue),
    Token(Arc<dyn SecretResolver>, SecretToken),
}

impl std::fmt::Debug for ArchiveCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCodec")
            .field("source", &self.bytes.name())
            .field("format", &self.format)
            .field("passphrase", &self.passphrase.is_some())
            .finish_non_exhaustive()
    }
}

impl ArchiveCodec {
    /// A codec over the bytes of an archive.
    pub fn new(bytes: Arc<dyn ByteSource>) -> Self {
        Self {
            bytes,
            format: None,
            limits: Limits::default(),
            passphrase: None,
            opened: Mutex::default(),
        }
    }

    /// The format that the caller expects. Without it, the driver finds it.
    #[must_use]
    pub fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// Applies this archive's explicit bounded read budget.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The passphrase of an encrypted UCS.
    #[must_use]
    pub fn passphrase(mut self, passphrase: &str) -> Self {
        self.passphrase = Some(Passphrase::Value(passphrase.to_owned().into()));
        self
    }

    /// Resolve a protected passphrase only when opening an encrypted archive.
    #[must_use]
    pub fn passphrase_token(
        mut self,
        resolver: Arc<dyn SecretResolver>,
        token: SecretToken,
    ) -> Self {
        self.passphrase = Some(Passphrase::Token(resolver, token));
        self
    }

    /// The files of the archive. One caller opens it, and the others wait. A
    /// failure is not kept, so the next read tries again.
    fn opened(&self, call: &Call) -> Result<Arc<ConfigSet>, Problem> {
        let mut opened = loop {
            match self.opened.try_lock() {
                Ok(opened) => break opened,
                Err(TryLockError::Poisoned(opened)) => break opened.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    call.check()?;
                    call.sleep(Duration::from_millis(10))?;
                }
            }
        };
        if let Some(set) = &*opened {
            call.check()?;
            return Ok(set.clone());
        }
        let set = Arc::new(self.open(call)?);
        *opened = Some(set.clone());
        Ok(set)
    }

    fn open(&self, call: &Call) -> Result<ConfigSet, Problem> {
        let give = || {
            let from_value = |secret: &SecretValue| {
                secret
                    .reveal_text()
                    .map(str::to_owned)
                    .map_err(|_| UcsError("archive passphrase is not UTF-8".into()))
            };
            let check = || {
                call.check()
                    .map_err(|_| UcsError("archive read cancelled".into()))
            };
            match &self.passphrase {
                Some(Passphrase::Value(secret)) => from_value(secret),
                Some(Passphrase::Token(resolver, token)) => {
                    check()?;
                    let secret = resolver
                        .resolve(&SecretLookup::from(token))
                        .map_err(|_| UcsError("archive passphrase resolver failed".into()))?
                        .ok_or_else(|| UcsError("archive passphrase is unavailable".into()))?;
                    check()?;
                    from_value(&secret)
                }
                None => Err(UcsError("archive passphrase is unavailable".into())),
            }
        };
        let open = bigip_driver_archive::Open {
            format: self.format,
            passphrase: self
                .passphrase
                .is_some()
                .then_some(&give as &PassphraseProvider<'_>),
        };
        let result =
            bigip_driver_archive::open_with_limits(call, self.bytes.as_ref(), open, self.limits);
        call.check()?;
        Ok(result?.set)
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
        Ok(read_set(&*self.opened(call)?, plan))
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

/// Managed projections from one opened archive, with the original archive digest.
///
/// It reads the archive one time, and answers each [`observe`](Self::observe)
/// from its view. The revision is the digest of the archive. An archive proves
/// nothing about a live device.
#[derive(Debug)]
pub struct ManagedArchive {
    view: View,
    options: Options,
}

impl ManagedArchive {
    /// Opens one archive and builds its view.
    /// # Errors
    /// The archive or its configuration could not be read.
    pub fn open(call: &Call, codec: &ArchiveCodec) -> Result<Self, Problem> {
        Self::from_set(call, codec.open(call)?)
    }

    /// Builds a view of an archive that the caller already opened.
    /// # Errors
    /// The archive configuration could not be loaded.
    pub fn from_set(call: &Call, set: ConfigSet) -> Result<Self, Problem> {
        let options = Options {
            revision: Revision::Fixed(format!("archive:{}", set.sha256)),
            implicit_empty_rules: set.format != Format::Qkview,
        };
        let source = Bound::Codec(Arc::new(OpenedArchive(set)));
        let view = crate::load(call, "archive", &source, &Read::kind("ltm virtual"))?;
        Ok(Self { view, options })
    }

    /// The canonical view of this archive.
    #[must_use]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// Returns only the requested managed fields.
    /// # Errors
    /// The projection names the same property more than once.
    pub fn observe(
        &self,
        id: &ObjectId,
        requested: &serde_json::Value,
    ) -> Result<Projected, Problem> {
        let Some(fields) = Fields::new(id.kind(), requested).map_err(|error| {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                format!("invalid projection: {error}"),
            )
        })?
        else {
            return Ok(Projected::Unknown);
        };
        Ok(fields.project(self.native(id, fields.native())))
    }

    /// Projects the native field names from the view.
    #[doc(hidden)]
    #[must_use]
    pub fn native(&self, id: &ObjectId, fields: &serde_json::Value) -> Projected {
        projection::observe_in(&self.view, id, fields, &self.options)
    }
}

fn read_set(set: &ConfigSet, asked: &ReadPlan) -> Batch {
    // The text holds every object of the configuration, so a read of kinds
    // gives all of them, and the links between them.
    let mut plan = asked.clone();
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
    let files = certificate::Files::of(set);
    for native in &mut batch.inputs {
        if set.format != Format::Qkview {
            crate::codec::listener::fill_saved(&mut native.input);
        }
        not_given(&mut native.input, set.format);
        #[cfg(feature = "certificates")]
        certificate::fill(&mut native.input, &files);
    }
    for input in crate::codec::variables::from_archive(set) {
        let key = ObjectRef::new(input.kind.clone(), input.name.as_ref().expect("a name"));
        if crate::in_kinds(&plan.kinds, &input.kind) || plan.names.contains(&key) {
            batch.absent.retain(|absent| *absent != key);
            let revision = None;
            batch.inputs.push(crate::Native { input, revision });
        }
    }
    // An SCF has only the variables that are not at their default, and the
    // configuration files of a UCS have none.
    let (variables, absent) = std::mem::take(&mut batch.absent)
        .into_iter()
        .partition(|key| bigip_planner::variables::is_variable(&key.kind));
    batch.absent = absent;
    let not_given = |key: ObjectRef| {
        let problem = Problem::new(
            Class::Unsupported,
            "bigip.archive.variable",
            format!("the archive does not give {key}, which does not show its value"),
        );
        (key, problem)
    };
    let variables: Vec<ObjectRef> = variables;
    let unread = variables.into_iter().map(not_given);
    batch.joined.unread.names.extend(unread);
    for kind in &asked.kinds {
        if let Some(problem) = crate::codec::not_in_text(kind) {
            batch.joined.unread.kinds.insert(kind.clone(), problem);
        }
    }
    batch.reach = match set.format {
        _ if plan.kinds.is_empty() => Reach::Kinds,
        Format::Ucs => Reach::Archive,
        _ => Reach::Text,
    };
    batch
}

/// Marks each field that the device sets and the text does not give, in an
/// object and in its parts. A `QKView` can leave data out, so a missing field
/// there is not known either. A field with a default keeps the default, and
/// the name of a part still gives the field that it is named after.
fn not_given(input: &mut Input, format: Format) {
    if let Some(known) = crate::schema().get(&input.kind) {
        let unproved = |field: &bigip_object::Field| {
            format == Format::Qkview
                && field.omitted.is_none()
                && known.named_after.as_deref() != Some(&*field.name)
        };
        for field in known.fields.iter().filter(|f| f.device || unproved(f)) {
            let name = &*field.name;
            let given = input.words.contains_key(name)
                || input.lists.contains_key(name)
                || input.collections.contains_key(name);
            if !given {
                input.not_given.insert(name.into());
            }
        }
    }
    for part in &mut input.parts {
        not_given(part, format);
    }
}

/// The fields of a certificate file, from the file in the archive.
#[cfg(feature = "certificates")]
mod certificate {
    use std::collections::BTreeMap;

    use bigip_driver_archive::ConfigSet;
    use bigip_driver_archive::certificates::{self, Facts, KeyError, last_parts, read};
    use bigip_object::Input;

    /// The certificate files of an archive, and the digest of the public key of
    /// each key file.
    pub(super) struct Files {
        certificates: BTreeMap<String, Vec<u8>>,
        keys: BTreeMap<String, Result<String, KeyError>>,
    }

    impl Files {
        pub(super) fn of(set: &ConfigSet) -> Self {
            Self {
                certificates: certificates::files(set),
                keys: certificates::keys(set),
            }
        }
    }

    fn stored<'f, T>(input: &Input, files: &'f BTreeMap<String, T>) -> Option<&'f T> {
        ["cache-path", "system-path"]
            .iter()
            .filter_map(|field| input.words.get(*field))
            .find_map(|path| files.get(&last_parts(path)?))
    }

    /// Fills what the file of a certificate or of a key gives.
    pub(super) fn fill(input: &mut Input, files: &Files) {
        match input.kind.path().as_str() {
            "sys/file/ssl-cert" => fill_certificate(input, &files.certificates),
            "sys/file/ssl-key" => {
                if let Some(key) = stored(input, &files.keys) {
                    give_key(input, key);
                }
            }
            _ => {}
        }
    }

    /// A key that cannot be read leaves its reason, so a program does not take
    /// it for a key that is different.
    fn give_key(input: &mut Input, key: &Result<String, KeyError>) {
        const FIELD: &str = "public-key";
        match key {
            Ok(digest) => {
                input.not_given.remove(FIELD);
                input.words.insert(FIELD.into(), digest.as_str().into());
            }
            Err(reason) => {
                input.failed.insert(FIELD.into(), reason.to_string().into());
            }
        }
    }

    /// Fills the facts of the first certificate of the file, and a part for
    /// each certificate of a bundle, as REST gives them. A file that the
    /// archive does not have, or cannot read, leaves the facts unread.
    fn fill_certificate(input: &mut Input, files: &BTreeMap<String, Vec<u8>>) {
        let Some(Ok(found)) = stored(input, files).map(|file| read(file)) else {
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
                    "sys/file/ssl-cert/bundle-certificates",
                    &format!("{name}.{position}"),
                );
                write(&mut part, facts);
                input.parts.push(part);
            }
        }
    }

    fn write(input: &mut Input, facts: &Facts) {
        let values = [
            ("subject", facts.subject.clone()),
            ("issuer", facts.issuer.clone()),
            ("serial-number", facts.serial.clone()),
            ("subject-alternative-name", facts.names.clone()),
            ("not-before", facts.not_before.to_string()),
            ("expiration-date", facts.expires.to_string()),
            ("key-type", facts.key_type.clone()),
            ("certificate-key-size", facts.key_size.to_string()),
            ("certificate-key-curve-name", facts.curve.clone()),
            ("fingerprint", facts.fingerprint.clone()),
        ];
        for (field, value) in values {
            input.not_given.remove(field);
            if !value.is_empty() {
                input.words.insert(field.into(), value.into());
            }
        }
        give_key(input, &facts.public_key);
    }
}
