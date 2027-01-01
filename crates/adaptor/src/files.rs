// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Files and artefacts: `FileTransfer`, an interface over the native file
//! calls of the drivers.
//!
//! An **area** is a named folder of the device. The files part of the
//! catalogue gives the path of each area, the carriers that can write and
//! read it, and the areas that each reader of a file accepts. A program never
//! gives a free path. Each transfer has a digest.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

use base64::Engine as _;
use bigip_call::{Advice, Call, Class, Delivery, Problem, RetryClass};
use bigip_driver_rest::RestDriver;
use bigip_driver_tmsh::TmshDriver;
use bigip_object::catalogue::{Catalogue, Part, Record};
use bigip_transport::{
    FileCarrier, HttpExchange, HttpRequest, ShellCarrier, ShellReply, ShellRequest, TmshCarrier,
    TmshRequest,
};
use bigip_transport_shell_over_rest::ShellOverRest;
use sha2::{Digest as _, Sha256};

use crate::access::Access;
use crate::cache::{Changes, Ongoing};
use crate::codec::variables::descriptions;
use crate::variable::Description;

pub mod artefact;
mod export;
mod ucs_download;

pub use ucs_download::EncryptedUcsReceipt;
#[cfg(not(target_family = "wasm"))]
mod local;
#[cfg(not(target_family = "wasm"))]
pub mod serve;
#[cfg(all(feature = "ssh", not(target_family = "wasm")))]
pub mod ssh_collection;

pub use export::Permit;

/// The carriers of one authenticated device connection, before role qualification.
#[derive(Clone)]
pub struct FileSession {
    rest: Option<Arc<dyn HttpExchange>>,
    sftp: Option<Arc<dyn FileCarrier>>,
    shell: Option<Arc<dyn ShellCarrier>>,
    tmsh: Arc<dyn TmshCarrier>,
    secrets: Option<Arc<dyn bigip_secrets::SecretResolver>>,
}

impl fmt::Debug for FileSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSession")
            .field("rest", &self.rest.is_some())
            .field("sftp", &self.sftp.is_some())
            .field("shell", &self.shell.is_some())
            .finish_non_exhaustive()
    }
}

impl FileSession {
    /// Builds file and utility carriers over the same REST login.
    #[must_use]
    pub fn rest(exchange: Arc<dyn HttpExchange>) -> Self {
        let shell = Arc::new(ShellOverRest::new(
            RestDriver::new(Arc::clone(&exchange)).with_classifier(crate::classify),
        ));
        Self {
            rest: Some(exchange),
            sftp: None,
            shell: Some(shell.clone()),
            tmsh: shell,
            secrets: None,
        }
    }

    /// Builds the file session from the tmsh, SFTP and shell carriers of one login.
    #[must_use]
    pub fn tmsh(
        tmsh: Arc<dyn TmshCarrier>,
        sftp: Option<Arc<dyn FileCarrier>>,
        shell: Option<Arc<dyn ShellCarrier>>,
    ) -> Self {
        Self {
            rest: None,
            sftp,
            shell,
            tmsh,
            secrets: None,
        }
    }

    /// Supplies the resolver for protected snapshot passphrases.
    #[must_use]
    pub fn with_secrets(mut self, secrets: Option<Arc<dyn bigip_secrets::SecretResolver>>) -> Self {
        self.secrets = secrets;
        self
    }

    pub(crate) fn transfer(&self, access: &Access) -> Transfer {
        Transfer {
            rest: self.rest.as_ref().map(|exchange| {
                RestDriver::new(Arc::clone(exchange)).with_classifier(crate::classify)
            }),
            sftp: self.sftp.clone(),
            shell: self.shell.clone(),
            tmsh: Some(Arc::clone(&self.tmsh)),
            permit: false,
            partition_only: access.grants.partition_only(),
            areas: vec![],
            changes: None,
        }
        .with_access(access)
    }

    pub(crate) fn make(
        &self,
        call: &Call,
        request: &artefact::Artefact,
        access: &Access,
        permit: Permit,
    ) -> Result<artefact::ArtefactRef, Problem> {
        let transfer = self.transfer(access);
        let call = &call
            .or_within(artefact::LIMIT)
            .long_exchange(artefact::EXCHANGE);
        if let Some(exchange) = &self.rest
            && let artefact::Artefact::Ucs {
                name,
                passphrase: Some(token),
            } = request
        {
            let mut driver = RestDriver::new(Arc::clone(exchange)).with_classifier(crate::classify);
            if let Some(resolver) = &self.secrets {
                driver = driver.with_secrets(Arc::clone(resolver));
            }
            let (made, identity) =
                artefact::make_with(call, request, &transfer, access, permit, |_| {
                    driver.carries_secrets()?;
                    let identity = driver.appliance_identity(call)?;
                    driver
                        .save_encrypted_ucs(call, name.as_str(), token)
                        .map_err(|problem| transfer.name_agent_sockets(call, problem))?;
                    Ok((identity, Vec::new()))
                })?;
            driver
                .verify_appliance(call, &identity, name.as_str())
                .map_err(|error| never(error.delivered(Delivery::Answered)))?;
            return Ok(made);
        }
        artefact::make(
            call,
            request,
            Arc::clone(&self.tmsh),
            &transfer,
            access,
            self.secrets.as_deref(),
            permit,
        )
    }

    /// Saves the running configuration of the named partitions, once.
    pub(crate) fn save(
        &self,
        call: &Call,
        access: &Access,
        partitions: &BTreeSet<Box<str>>,
    ) -> Result<(), Problem> {
        if partitions.is_empty() || partitions.contains("Common") {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.save.partitions",
                "name one partition or more to save, without Common",
            ));
        }
        let grants = &access.grants;
        let (Some(body), Some(command)) = (
            grants.rest_save(partitions),
            grants.save_command(partitions),
        ) else {
            let names: Vec<&str> = partitions.iter().map(AsRef::as_ref).collect();
            return Err(never(Problem::new(
                Class::Denied,
                "bigip.access.partition",
                format!(
                    "the roles of {} do not permit a save of {}",
                    access.account.name,
                    names.join(", ")
                ),
            )));
        };
        let call = &call.or_within(artefact::LIMIT);
        if let Some(exchange) = &self.rest {
            let request = HttpRequest::new("POST", "/mgmt/tm/sys/config").json(&body.to_string());
            return RestDriver::new(Arc::clone(exchange))
                .with_classifier(crate::classify)
                .send_raw(call, &request, RetryClass::Once)
                .map(|_| ());
        }
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        TmshDriver::new(Arc::clone(&self.tmsh))
            .with_classifier(crate::classify)
            .run(call, &request, RetryClass::Once)
            .map(|_| ())
    }
}

/// The size of a part through REST.
const REST_PART: usize = 1024 * 1024;

/// The error of a file operation: the one error taxonomy.
pub type FileError = Problem;

/// A carrier of file content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Carrier {
    /// The device gets the content from a URL.
    Url,
    /// The REST file transfer routes, in parts.
    Rest,
    /// SFTP.
    Sftp,
    /// Base64 in parts through a device shell.
    Shell,
}

impl Carrier {
    /// The name in the catalogue.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::Rest => "rest",
            Self::Sftp => "sftp",
            Self::Shell => "shell",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Url, Self::Rest, Self::Sftp, Self::Shell]
            .into_iter()
            .find(|c| c.as_str() == name)
    }
}

/// A named folder of the device, such as `shared-tmp`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Area(Box<str>);

impl Area {
    /// The area with this ID.
    #[must_use]
    pub fn new(id: &str) -> Self {
        Self(id.into())
    }

    /// The ID.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An area, and what one session can do in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaCapability {
    /// The area.
    pub area: Area,
    /// Its folder on the device.
    pub path: Box<str>,
    /// The carriers that this session can write it with, best first.
    pub write: Vec<Carrier>,
    /// The carriers that this session can read it with, best first.
    pub read: Vec<Carrier>,
    /// Whether this session can remove a file from it.
    pub remove: bool,
}

/// The name of a file in an area: letters, digits, `.`, `_` and `-`, not
/// first a `.`, at most 128 characters. It never names a folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileName(Box<str>);

impl FileName {
    /// A checked name.
    ///
    /// # Errors
    /// `invalid`, code `bigip.file.name`, for a name that is not of the form.
    pub fn new(name: &str) -> Result<Self, FileError> {
        let good = !name.is_empty()
            && name.len() <= 128
            && !name.starts_with(['.', '-'])
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if good {
            Ok(Self(name.into()))
        } else {
            Err(never(Problem::new(
                Class::Invalid,
                "bigip.file.name",
                format!(
                    "{name:?} is not a file name: use letters, digits, '.', '_' and '-', and begin with a letter, a digit or '_'"
                ),
            )))
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The SHA-256 digest of file content, in hexadecimal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(Box<str>);

impl Digest {
    /// The digest of these bytes.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self::from_sha256(Sha256::digest(bytes).into())
    }

    /// A digest from the 32 bytes of an existing SHA-256 calculation.
    #[must_use]
    pub fn from_sha256(bytes: [u8; 32]) -> Self {
        Self(hex::encode(bytes).into())
    }

    /// A digest from its hexadecimal form.
    ///
    /// # Errors
    /// `invalid`, code `bigip.file.digest-form`, for text that is not 64
    /// hexadecimal digits.
    pub fn from_hex(text: &str) -> Result<Self, FileError> {
        if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(text.to_ascii_lowercase().into()))
        } else {
            Err(never(Problem::new(
                Class::Invalid,
                "bigip.file.digest-form",
                "a digest is 64 hexadecimal digits of SHA-256",
            )))
        }
    }

    /// The hexadecimal form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The content of an upload, read in parts.
pub trait ByteSource {
    /// The size of the whole content.
    fn size(&self) -> u64;

    /// Reads the next part into the buffer, and gives its length; 0 at the
    /// end.
    ///
    /// # Errors
    /// A problem of the source.
    fn read_part(&mut self, buf: &mut [u8]) -> Result<usize, FileError>;
}

/// Content in memory.
#[derive(Debug)]
pub struct Bytes<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    /// The content.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
}

impl ByteSource for Bytes<'_> {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_part(&mut self, buf: &mut [u8]) -> Result<usize, FileError> {
        let rest = &self.bytes[self.at..];
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        Ok(n)
    }
}

/// A file on the device: an area and a name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceFile {
    /// The area.
    pub area: Area,
    /// The name.
    pub name: FileName,
    /// The path on the device, from the catalogue.
    pub path: Box<str>,
}

/// What proves that the device has the content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verified {
    /// The digest on the device is the digest of the source.
    Digest,
    /// The session cannot read a digest on the device. An equal size
    /// proves only the size.
    NotVerified,
}

/// A file that an upload staged on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    /// The file.
    pub file: DeviceFile,
    /// Its size.
    pub size: u64,
    /// The digest of the source.
    pub digest: Digest,
    /// What proves the content.
    pub verified: Verified,
    /// The carrier that wrote it.
    pub carrier: Carrier,
}

/// A file that a download got.
#[derive(Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The content.
    pub bytes: Vec<u8>,
    /// Its digest.
    pub digest: Digest,
    /// The file is not encrypted, and only `permit_unencrypted_export` made
    /// this download possible.
    pub unencrypted_export: bool,
}

impl fmt::Debug for Fetched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fetched")
            .field("size", &self.bytes.len())
            .field("digest", &self.digest)
            .field("unencrypted_export", &self.unencrypted_export)
            .finish_non_exhaustive()
    }
}

/// The file calls of one session, over the native file calls of its
/// drivers. It selects one carrier for each operation from the capabilities
/// of the session.
pub trait FileTransfer {
    /// The areas, and what this session can do in each.
    fn areas(&self) -> &[AreaCapability];

    /// Writes content to a file in an area, and compares the digest on the
    /// device with the digest of the source.
    ///
    /// # Errors
    /// `denied` when no carrier of this session can write the area;
    /// `invalid` when the source does not have the digest; `integrity` when
    /// the device has other content. A failure after a part went removes
    /// the partial file, or names it in the problem.
    fn upload(
        &self,
        call: &Call,
        area: &Area,
        name: &FileName,
        bytes: &mut dyn ByteSource,
        digest: &Digest,
    ) -> Result<Staged, FileError>;

    /// Reads a file, at most `limit` bytes, and gives its content and digest.
    ///
    /// # Errors
    /// `denied` when no carrier of this session can read the area;
    /// `invalid` for a file larger than the limit.
    fn download(&self, call: &Call, file: &DeviceFile, limit: u64) -> Result<Fetched, FileError>;

    /// Removes a staged file.
    ///
    /// # Errors
    /// `denied` when this session cannot remove a file from the area.
    fn remove(&self, call: &Call, file: &DeviceFile) -> Result<(), FileError>;
}

fn never(mut problem: Problem) -> Problem {
    problem.retry = Advice::Never;
    problem
}

fn bad(record: &Record, what: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.catalogue.files",
        format!("{} {}: {what}", record.record, record.id),
    )
}

/// One area of the files part of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaRecord {
    /// The area.
    pub area: Area,
    /// Its folder.
    pub path: Box<str>,
    /// The carriers that can write it.
    pub write: Vec<Carrier>,
    /// The carriers that can read it.
    pub read: Vec<Carrier>,
}

/// One reader of a file: the areas that a command reads a file from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reader {
    /// The command, such as `load sys config merge`.
    pub command: Box<str>,
    /// The areas for an administrator.
    pub administrator: Vec<Area>,
    /// The areas for a role of one partition.
    pub partition: Vec<Area>,
    /// Whether the command also reads a URL.
    pub url: bool,
}

/// The files part of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    areas: Vec<AreaRecord>,
    uploads: BTreeMap<Area, Box<str>>,
    downloads: BTreeMap<Area, Box<str>>,
    readers: Vec<Reader>,
}

fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|w| !w.is_empty())
}

impl Files {
    /// Reads the files records of a catalogue.
    ///
    /// # Errors
    /// `invalid` for a record without its facts, or with an unknown carrier
    /// or area.
    pub fn read(catalogue: &Catalogue) -> Result<Self, Problem> {
        let mut files = Self::default();
        let carriers = |record: &Record, name: &str| -> Result<Vec<Carrier>, Problem> {
            list(record.get(name).unwrap_or_default())
                .map(|w| Carrier::named(w).ok_or_else(|| bad(record, name)))
                .collect()
        };
        for record in catalogue.records_of(Part::Adaptor, "area") {
            files.areas.push(AreaRecord {
                area: Area::new(&record.id),
                path: record
                    .get("path")
                    .ok_or_else(|| bad(record, "path"))?
                    .into(),
                write: carriers(record, "write")?,
                read: carriers(record, "read")?,
            });
        }
        let known = |record: &Record, id: &str| -> Result<Area, Problem> {
            let area = Area::new(id);
            if files.areas.iter().any(|a| a.area == area) {
                Ok(area)
            } else {
                Err(bad(record, "an area that is not in the catalogue"))
            }
        };
        for record in catalogue.records_of(Part::Rest, "file-route") {
            let area = known(record, record.get("area").unwrap_or_default())?;
            match record.get("direction") {
                Some("upload") => files.uploads.insert(area, record.id.clone()),
                Some("download") => files.downloads.insert(area, record.id.clone()),
                _ => return Err(bad(record, "direction")),
            };
        }
        for record in catalogue.records_of(Part::Tmsh, "file-reader") {
            let areas = |name: &str| -> Result<Vec<Area>, Problem> {
                list(record.get(name).unwrap_or_default())
                    .map(|id| known(record, id))
                    .collect()
            };
            files.readers.push(Reader {
                command: record.id.clone(),
                administrator: areas("administrator")?,
                partition: areas("partition")?,
                url: record.get("url") == Some("yes"),
            });
        }
        Ok(files)
    }

    /// The areas.
    #[must_use]
    pub fn areas(&self) -> &[AreaRecord] {
        &self.areas
    }

    /// The REST upload route of an area.
    #[must_use]
    pub fn upload_route(&self, area: &Area) -> Option<&str> {
        self.uploads.get(area).map(AsRef::as_ref)
    }

    /// The REST download route of an area.
    #[must_use]
    pub fn download_route(&self, area: &Area) -> Option<&str> {
        self.downloads.get(area).map(AsRef::as_ref)
    }

    /// The reader of a command.
    #[must_use]
    pub fn reader(&self, command: &str) -> Option<&Reader> {
        self.readers.iter().find(|r| &*r.command == command)
    }
}

/// The files part of the catalogue of the adaptor.
///
/// # Panics
/// If the compiled catalogue has files records that do not read, which the
/// tests of the build prevent.
#[must_use]
pub fn files() -> &'static Files {
    static FILES: OnceLock<Files> = OnceLock::new();
    FILES.get_or_init(|| Files::read(crate::catalogue()).expect("the files records read"))
}

/// The file transfer of one session, over its REST driver, its SFTP and its
/// device shell. Each is optional; the access of the session decides which
/// of them it can use.
pub struct Transfer {
    rest: Option<RestDriver<Arc<dyn HttpExchange>>>,
    sftp: Option<Arc<dyn FileCarrier>>,
    shell: Option<Arc<dyn ShellCarrier>>,
    tmsh: Option<Arc<dyn TmshCarrier>>,
    /// The caller permits the export of a configuration without encryption.
    permit: bool,
    partition_only: bool,
    areas: Vec<AreaCapability>,
    changes: Option<Changes>,
}

impl fmt::Debug for Transfer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transfer")
            .field("rest", &self.rest.is_some())
            .field("sftp", &self.sftp.is_some())
            .field("shell", &self.shell.is_some())
            .field("tmsh", &self.tmsh.is_some())
            .field("permit_unencrypted_export", &self.permit)
            .field("partition_only", &self.partition_only)
            .field("areas", &self.areas)
            .finish_non_exhaustive()
    }
}

/// The socket that `gpg-agent` leaves in the home folder of an account after
/// an encrypted save over tmsh. It stops later UCS saves over REST.
fn agent_socket(account: &str) -> Option<String> {
    let plain = account.starts_with(|c: char| c.is_ascii_alphanumeric())
        && account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let home = match account {
        "root" => "/root".into(),
        _ => format!("/home/{account}"),
    };
    plain.then(|| format!("{home}/.gnupg/S.gpg-agent"))
}

fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', r"'\''"))
}

impl Transfer {
    /// The same transfer, whose writes empty the caches of the device.
    #[must_use]
    pub fn watched_by(mut self, changes: &Changes) -> Self {
        self.changes = Some(changes.clone());
        self
    }

    fn writing(&self) -> Option<Ongoing> {
        self.changes.as_ref().map(|changes| changes.during("file"))
    }

    /// The file transfer of a session with this access, and no carrier yet.
    #[must_use]
    pub fn new(access: &Access) -> Self {
        Self {
            rest: None,
            sftp: None,
            shell: None,
            tmsh: None,
            permit: false,
            partition_only: access.grants.partition_only(),
            areas: vec![],
            changes: None,
        }
        .with_access(access)
    }

    fn with_access(mut self, access: &Access) -> Self {
        let files_utility = access.grants.utility("files");
        let rest = self.rest.is_some() && files_utility;
        let sftp = self.sftp.is_some() && files_utility && access.sftp();
        let shell = self.shell.is_some() && files_utility && access.device_shell();
        let catalogue = files();
        self.areas = catalogue
            .areas()
            .iter()
            .map(|record| {
                let has = |carrier: Carrier, routed: bool| match carrier {
                    Carrier::Rest => rest && routed,
                    Carrier::Sftp => sftp,
                    Carrier::Shell => shell,
                    Carrier::Url => false,
                };
                // The best first: one stream, then parts, then the shell.
                let order = [Carrier::Sftp, Carrier::Rest, Carrier::Shell];
                let write = order
                    .into_iter()
                    .filter(|c| record.write.contains(c))
                    .filter(|c| has(*c, catalogue.upload_route(&record.area).is_some()))
                    .collect();
                let read = order
                    .into_iter()
                    .filter(|c| record.read.contains(c))
                    .filter(|c| has(*c, catalogue.download_route(&record.area).is_some()))
                    .collect();
                AreaCapability {
                    area: record.area.clone(),
                    path: record.path.clone(),
                    write,
                    read,
                    remove: sftp || shell,
                }
            })
            .collect();
        self
    }

    /// Adds the REST driver of the session, and applies the access again.
    #[must_use]
    pub fn with_rest(mut self, exchange: Arc<dyn HttpExchange>, access: &Access) -> Self {
        self.rest = Some(RestDriver::new(exchange).with_classifier(crate::classify));
        self.with_access(access)
    }

    /// Adds the SFTP carrier of the session, and applies the access again.
    #[must_use]
    pub fn with_sftp(mut self, carrier: Arc<dyn FileCarrier>, access: &Access) -> Self {
        self.sftp = Some(carrier);
        self.with_access(access)
    }

    /// Adds the device shell of the session, and applies the access again.
    #[must_use]
    pub fn with_shell(mut self, carrier: Arc<dyn ShellCarrier>, access: &Access) -> Self {
        self.shell = Some(carrier);
        self.with_access(access)
    }

    /// Permits downloads of a UCS or an SCF without encryption from a device in
    /// FIPS mode or Common Criteria mode, or whose mode the SDK cannot read.
    /// Without this, they are refused. [`Fetched::unencrypted_export`] shows
    /// each download that needed it.
    #[must_use]
    pub const fn permit_unencrypted_export(mut self) -> Self {
        self.permit = true;
        self
    }

    /// Refuses to give out a file of a configuration without encryption, as
    /// [`export`] says. True if only the permission makes the export possible.
    fn check_export(
        &self,
        call: &Call,
        file: &DeviceFile,
        permit: bool,
    ) -> Result<bool, FileError> {
        let is_scf = file.area.as_str() == "scf";
        if !is_scf && file.area.as_str() != "ucs" {
            return Ok(false);
        }
        let Err(refused) = export::check(|variable| self.db_value(call, variable)) else {
            return Ok(false);
        };
        if !is_scf && export::is_encrypted(&self.start(call, file)?) {
            return Ok(false);
        }
        if permit {
            return Ok(true);
        }
        Err(refused.target(file.path.as_ref()))
    }

    fn db_value(&self, call: &Call, variable: &str) -> Result<Option<String>, FileError> {
        if let Some(rest) = &self.rest {
            return match rest.get(call, &format!("/mgmt/tm/sys/db/{variable}")) {
                Ok(reply) => Ok(Some(reply["value"].as_str().unwrap_or_default().into())),
                Err(problem) if bigip_driver_rest::is_absent(&problem) => Ok(None),
                Err(problem) => Err(problem),
            };
        }
        if let Some(tmsh) = &self.tmsh {
            let driver = TmshDriver::new(Arc::clone(tmsh)).with_classifier(crate::classify);
            return export::tmsh_value(call, &driver, variable);
        }
        let Some(shell) = self.shell() else {
            return Ok(Some(String::new()));
        };
        let command = format!("tmsh -q -c {}", quote(&export::list(variable)));
        let reply = shell.read(call, &ShellRequest::new(command))?.finished()?;
        Ok(export::shell_value(&reply))
    }

    /// The descriptions of the database variables, from the file of the defaults
    /// of the device. No other source of a running device has them.
    ///
    /// # Errors
    /// `denied` without a device shell, which only an administrator has; a
    /// problem of the carrier.
    pub fn variable_descriptions(
        &self,
        call: &Call,
    ) -> Result<BTreeMap<String, Description>, FileError> {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let file = DeviceFile {
            area: Area::new("defaults"),
            name: FileName::new("BigDB.dat")?,
            path: "/defaults/BigDB.dat".into(),
        };
        if self.shell().is_none() {
            return Err(no_carrier(&file, "read"));
        }
        let bytes = self.fetch(call, Carrier::Shell, &file, LIMIT)?;
        Ok(descriptions(&String::from_utf8_lossy(&bytes)))
    }

    /// The first bytes of a file. Empty if no carrier can read only them.
    fn start(&self, call: &Call, file: &DeviceFile) -> Result<Vec<u8>, FileError> {
        let carriers = &self.checked_area(file)?.read;
        if carriers.contains(&Carrier::Shell)
            && let Some(shell) = &self.shell
        {
            let command = format!(
                "dd if={} bs={} skip=0 count=1 2>/dev/null | base64 -w0",
                quote(&file.path),
                export::START
            );
            let text = Self::read_shell(&**shell, call, command)?;
            return base64::engine::general_purpose::STANDARD
                .decode(text.trim())
                .map_err(|_| short(file));
        }
        if carriers.contains(&Carrier::Rest)
            && let Some(rest) = &self.rest
            && let Some(route) = files().download_route(&file.area)
        {
            let name = file.name.as_str();
            return Ok(rest
                .download_part(call, route, name, 0, export::START as u64)?
                .0);
        }
        Ok(Vec::new())
    }

    /// The capability of an area.
    ///
    /// # Errors
    /// `invalid`, code `bigip.file.area`, for an area that is not in the
    /// catalogue.
    pub fn area(&self, area: &Area) -> Result<&AreaCapability, FileError> {
        self.areas.iter().find(|a| &a.area == area).ok_or_else(|| {
            never(Problem::new(
                Class::Invalid,
                "bigip.file.area",
                format!("{area} is not an area of the catalogue"),
            ))
        })
    }

    /// The file of a name in an area.
    ///
    /// # Errors
    /// As [`Self::area`].
    pub fn file(&self, area: &Area, name: &FileName) -> Result<DeviceFile, FileError> {
        let capability = self.area(area)?;
        Ok(DeviceFile {
            area: area.clone(),
            name: name.clone(),
            path: format!("{}/{}", capability.path, name.as_str()).into(),
        })
    }

    fn checked_area(&self, file: &DeviceFile) -> Result<&AreaCapability, FileError> {
        let area = self.area(&file.area)?;
        if file.path.as_ref() != format!("{}/{}", area.path, file.name.as_str()) {
            return Err(never(Problem::new(
                Class::Invalid,
                "bigip.file.area",
                "the file path does not match its catalogue area and name",
            )));
        }
        Ok(area)
    }

    /// The first area that a reader of a file accepts for this session and
    /// that a carrier of this session can write. `None` when there is none:
    /// then only a URL or a field can carry the content.
    #[must_use]
    pub fn area_for(&self, command: &str) -> Option<&AreaCapability> {
        let reader = files().reader(command)?;
        let accepted = if self.partition_only {
            &reader.partition
        } else {
            &reader.administrator
        };
        accepted.iter().find_map(|area| {
            self.areas
                .iter()
                .find(|a| &a.area == area && !a.write.is_empty())
        })
    }

    fn shell(&self) -> Option<&Arc<dyn ShellCarrier>> {
        self.shell
            .as_ref()
            .filter(|_| self.areas.iter().any(|a| a.write.contains(&Carrier::Shell)))
    }

    fn run_shell(
        shell: &dyn ShellCarrier,
        call: &Call,
        request: &ShellRequest,
    ) -> Result<String, FileError> {
        Self::shell_text(shell.run(call, request)?)
    }

    /// Runs a command that only reads.
    fn read_shell(
        shell: &dyn ShellCarrier,
        call: &Call,
        command: String,
    ) -> Result<String, FileError> {
        Self::shell_text(shell.read(call, &ShellRequest::new(command))?)
    }

    /// Runs a command that shows facts of a file. The command sends its errors to
    /// the output, because the REST shell has no other text.
    fn read_facts(
        shell: &dyn ShellCarrier,
        call: &Call,
        command: String,
    ) -> Result<String, FileError> {
        let mut reply = shell.read(call, &ShellRequest::new(command))?;
        if reply.exit.is_none_or(|code| code == 0) {
            return Self::shell_text(reply);
        }
        reply.stderr.append(&mut reply.stdout);
        let is_absent =
            String::from_utf8_lossy(&reply.stderr).contains("No such file or directory");
        Self::shell_text(reply).map_err(|mut problem| {
            // A file that the account cannot read stays a refusal.
            if is_absent {
                problem.class = Class::NotFound;
                problem.code = "bigip.file.absent".into();
            }
            problem
        })
    }

    fn shell_text(reply: ShellReply) -> Result<String, FileError> {
        let reply = reply.finished()?;
        if reply.exit.is_some_and(|code| code != 0) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.file.shell",
                format!(
                    "the device shell refused the file command: {}",
                    String::from_utf8_lossy(&reply.stderr).trim()
                ),
            )
            .delivered(Delivery::Answered));
        }
        Ok(String::from_utf8_lossy(&reply.stdout).into_owned())
    }

    /// The digest of a file on the device, where a device shell can read it.
    fn device_digest(&self, call: &Call, file: &DeviceFile) -> Result<Option<Digest>, FileError> {
        let Some(shell) = self.shell() else {
            return Ok(None);
        };
        Self::shell_digest(&**shell, call, &file.path).map(Some)
    }

    pub(crate) fn shell_digest(
        shell: &dyn ShellCarrier,
        call: &Call,
        path: &str,
    ) -> Result<Digest, FileError> {
        let out = Self::read_shell(shell, call, format!("sha256sum -- {}", quote(path)))?;
        let hex = out.split_whitespace().next().unwrap_or_default();
        Digest::from_hex(hex).map_err(|_| {
            Problem::new(
                Class::Integrity,
                "bigip.file.digest",
                format!("the device gave no digest of {path}"),
            )
            .delivered(Delivery::Answered)
        })
    }

    fn send(
        &self,
        call: &Call,
        carrier: Carrier,
        file: &DeviceFile,
        content: &[u8],
    ) -> Result<(), FileError> {
        match carrier {
            Carrier::Sftp => {
                let sftp = self
                    .sftp
                    .as_ref()
                    .ok_or_else(|| no_carrier(file, "write"))?;
                sftp.put(call, &file.path, content)
            }
            Carrier::Rest => {
                let rest = self
                    .rest
                    .as_ref()
                    .ok_or_else(|| no_carrier(file, "write"))?;
                let route = files()
                    .upload_route(&file.area)
                    .ok_or_else(|| no_carrier(file, "write"))?;
                let total = content.len() as u64;
                if content.is_empty() {
                    return Err(never(Problem::new(
                        Class::Invalid,
                        "bigip.file.empty",
                        "REST does not upload an empty file",
                    )));
                }
                let mut offset = 0;
                for part in content.chunks(REST_PART) {
                    rest.upload_part(call, route, file.name.as_str(), offset, total, part)?;
                    offset += part.len() as u64;
                }
                Ok(())
            }
            Carrier::Shell => {
                let shell = self
                    .shell
                    .as_ref()
                    .ok_or_else(|| no_carrier(file, "write"))?;
                let path = quote(&file.path);
                Self::run_shell(
                    &**shell,
                    call,
                    &ShellRequest::new(format!("umask 077; : > {path}")),
                )?;
                for part in content.chunks(shell.part_size()) {
                    Self::run_shell(
                        &**shell,
                        call,
                        &ShellRequest::new(format!("cat >> {path}")).input(part.to_vec()),
                    )?;
                }
                Ok(())
            }
            Carrier::Url => Err(no_carrier(file, "write")),
        }
    }

    fn fetch(
        &self,
        call: &Call,
        carrier: Carrier,
        file: &DeviceFile,
        limit: u64,
    ) -> Result<Vec<u8>, FileError> {
        match carrier {
            Carrier::Sftp => {
                let sftp = self.sftp.as_ref().ok_or_else(|| no_carrier(file, "read"))?;
                sftp.get(call, &file.path, limit)
            }
            Carrier::Rest => {
                let rest = self.rest.as_ref().ok_or_else(|| no_carrier(file, "read"))?;
                let route = files()
                    .download_route(&file.area)
                    .ok_or_else(|| no_carrier(file, "read"))?;
                let mut out = Vec::new();
                let mut expected_total = None;
                loop {
                    let (part, total) = rest.download_part(
                        call,
                        route,
                        file.name.as_str(),
                        out.len() as u64,
                        REST_PART as u64,
                    )?;
                    if total > limit {
                        return Err(too_large(file, limit));
                    }
                    if *expected_total.get_or_insert(total) != total {
                        return Err(Problem::new(
                            Class::Integrity,
                            "bigip.file.range",
                            format!("{} changed size during the REST download", file.path),
                        )
                        .delivered(Delivery::Answered));
                    }
                    if part.is_empty() && (out.len() as u64) < total {
                        return Err(short(file));
                    }
                    out.extend_from_slice(&part);
                    if out.len() as u64 >= total {
                        out.truncate(usize::try_from(total).unwrap_or(usize::MAX));
                        return Ok(out);
                    }
                }
            }
            Carrier::Shell => {
                let shell = self
                    .shell
                    .as_ref()
                    .ok_or_else(|| no_carrier(file, "read"))?;
                let path = quote(&file.path);
                // `dd` follows a link, so the size must be of its target too.
                let command = format!("stat -L -c %s -- {path} 2>&1");
                let size = Self::read_facts(&**shell, call, command)?;
                let size: u64 = size.trim().parse().map_err(|_| {
                    Problem::new(
                        Class::NotFound,
                        "bigip.file.absent",
                        format!("{} is absent", file.path),
                    )
                    .delivered(Delivery::Answered)
                })?;
                if size > limit {
                    return Err(too_large(file, limit));
                }
                let bytes = shell.part_size();
                let mut out = Vec::new();
                let mut index = 0;
                while (out.len() as u64) < size {
                    let command = format!(
                        "dd if={path} bs={bytes} skip={index} count=1 2>/dev/null | base64 -w0"
                    );
                    let text = Self::read_shell(&**shell, call, command)?;
                    let part = base64::engine::general_purpose::STANDARD
                        .decode(text.trim())
                        .map_err(|_| short(file))?;
                    let expected = (size - out.len() as u64).min(bytes as u64);
                    if (part.len() as u64) < expected {
                        return Err(short(file));
                    }
                    if part.len() as u64 > expected {
                        return Err(Problem::new(
                            Class::Integrity,
                            "bigip.file.range",
                            format!("{} gave more bytes than its reported size", file.path),
                        )
                        .delivered(Delivery::Answered));
                    }
                    out.extend_from_slice(&part);
                    index += 1;
                }
                Ok(out)
            }
            Carrier::Url => Err(no_carrier(file, "read")),
        }
    }

    fn delete(&self, call: &Call, file: &DeviceFile) -> Result<(), FileError> {
        self.checked_area(file)?;
        if let Some(sftp) = &self.sftp
            && self.areas.iter().any(|a| a.write.contains(&Carrier::Sftp))
        {
            return sftp.remove(call, &file.path);
        }
        if let Some(shell) = self.shell() {
            return Self::run_shell(
                &**shell,
                call,
                &ShellRequest::new(format!("rm -f -- {}", quote(&file.path))),
            )
            .map(|_| ());
        }
        Err(never(Problem::new(
            Class::Denied,
            "bigip.file.remove",
            format!("this account cannot remove {}", file.path),
        )))
    }
}

fn no_carrier(file: &DeviceFile, what: &str) -> Problem {
    never(Problem::new(
        Class::Denied,
        "bigip.file.carrier",
        format!(
            "no carrier of this session can {what} the area {}; a source URL or a field can carry the content",
            file.area
        ),
    ))
}

fn too_large(file: &DeviceFile, limit: u64) -> Problem {
    never(
        Problem::new(
            Class::Invalid,
            "bigip.file.limit",
            format!("{} is larger than the limit of {limit} bytes", file.path),
        )
        .delivered(Delivery::Answered),
    )
}

fn short(file: &DeviceFile) -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.file.short",
        format!("the device gave less of {} than its size", file.path),
    )
    .delivered(Delivery::Answered)
}

impl FileTransfer for Transfer {
    fn areas(&self) -> &[AreaCapability] {
        &self.areas
    }

    fn upload(
        &self,
        call: &Call,
        area: &Area,
        name: &FileName,
        bytes: &mut dyn ByteSource,
        digest: &Digest,
    ) -> Result<Staged, FileError> {
        let file = self.file(area, name)?;
        let carrier = *self
            .area(area)?
            .write
            .first()
            .ok_or_else(|| no_carrier(&file, "write"))?;
        let size = bytes.size();
        let mut content = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        let mut buf = vec![0; REST_PART];
        loop {
            let n = bytes.read_part(&mut buf)?;
            if n == 0 {
                break;
            }
            content.extend_from_slice(&buf[..n]);
        }
        if content.len() as u64 != size || &Digest::of(&content) != digest {
            return Err(never(Problem::new(
                Class::Invalid,
                "bigip.file.source",
                "the source does not have the size or the digest that it gives",
            )));
        }
        let _writes = self.writing();
        if let Err(problem) = self.send(call, carrier, &file, &content) {
            return Err(self.clean_up(call, &file, problem));
        }
        let verified = match self.device_digest(call, &file) {
            Ok(Some(found)) if &found == digest => Verified::Digest,
            Ok(Some(_)) => {
                let problem = Problem::new(
                    Class::Integrity,
                    "bigip.file.digest",
                    format!("{} on the device has other content", file.path),
                )
                .delivered(Delivery::Answered);
                return Err(self.clean_up(call, &file, problem));
            }
            Ok(None) => Verified::NotVerified,
            Err(problem) => return Err(self.clean_up(call, &file, problem)),
        };
        Ok(Staged {
            file,
            size,
            digest: digest.clone(),
            verified,
            carrier,
        })
    }

    fn download(&self, call: &Call, file: &DeviceFile, limit: u64) -> Result<Fetched, FileError> {
        self.download_with(call, file, limit, self.permit)
    }

    fn remove(&self, call: &Call, file: &DeviceFile) -> Result<(), FileError> {
        let _writes = self.writing();
        self.delete(call, file)
    }
}

impl Transfer {
    fn download_with(
        &self,
        call: &Call,
        file: &DeviceFile,
        limit: u64,
        permit: bool,
    ) -> Result<Fetched, FileError> {
        let carriers = &self.checked_area(file)?.read;
        let first = *carriers.first().ok_or_else(|| no_carrier(file, "read"))?;
        let unencrypted_export = self
            .check_export(call, file, permit)
            .map_err(|problem| self.name_missing(call, file, problem))?;
        // Without the shell, SFTP possibly cannot read the folders of archives.
        let carrier = if unencrypted_export && carriers.contains(&Carrier::Shell) {
            Carrier::Shell
        } else {
            first
        };
        let bytes = self
            .fetch(call, carrier, file, limit)
            .map_err(|problem| self.name_missing(call, file, problem))?;
        let digest = Digest::of(&bytes);
        Ok(Fetched {
            bytes,
            digest,
            unencrypted_export,
        })
    }

    /// The problem of a download, or the absence of the file if the device shell
    /// shows it. It is always an error, so a refusal of an export stays one.
    fn name_missing(&self, call: &Call, file: &DeviceFile, problem: FileError) -> FileError {
        let is_final = matches!(
            problem.class,
            Class::Invalid | Class::NotFound | Class::Denied | Class::Refused
        );
        let Some(shell) = self.shell().filter(|_| is_final) else {
            return problem;
        };
        let command = format!("stat -L -c %s -- {} 2>&1", quote(&file.path));
        match Self::read_facts(&**shell, call, command) {
            Err(absent) if absent.code == "bigip.file.absent" => absent,
            _ => problem,
        }
    }

    /// The size and the digest of a file on the device: through the device
    /// shell, or else by a download of the whole file.
    ///
    /// # Errors
    /// `not-found` for no file; a problem of the carrier; the refusal of the
    /// download.
    pub fn describe(&self, call: &Call, file: &DeviceFile) -> Result<(u64, Digest), FileError> {
        self.describe_with(call, file, self.permit)
    }

    fn describe_with(
        &self,
        call: &Call,
        file: &DeviceFile,
        permit: bool,
    ) -> Result<(u64, Digest), FileError> {
        let area = self.checked_area(file)?;
        if area.read.contains(&Carrier::Shell)
            && let Some(shell) = self.shell()
        {
            let path = quote(&file.path);
            let command = format!("stat -L -c %s -- {path} 2>&1 && sha256sum -- {path} 2>&1");
            let out = Self::read_facts(&**shell, call, command)?;
            let mut words = out.split_whitespace();
            let size = words.next().and_then(|w| w.parse().ok());
            let digest = words.next().and_then(|w| Digest::from_hex(w).ok());
            return match (size, digest) {
                (Some(size), Some(digest)) => Ok((size, digest)),
                _ => Err(Problem::new(
                    Class::NotFound,
                    "bigip.file.absent",
                    format!("{} is absent", file.path),
                )
                .delivered(Delivery::Answered)),
            };
        }
        let fetched = self.download_with(call, file, u64::MAX, permit)?;
        Ok((fetched.bytes.len() as u64, fetched.digest))
    }

    /// The paths that have no file now. None without a device shell.
    fn absent(&self, call: &Call, paths: &[String]) -> Result<Option<Vec<String>>, FileError> {
        let Some(shell) = self.shell() else {
            return Ok(None);
        };
        let tests: Vec<String> = paths
            .iter()
            .map(|path| format!("[ -e {0} ] || echo {0}", quote(path)))
            .collect();
        let out = Self::read_shell(&**shell, call, tests.join("; "))?;
        let absent = |path: &&String| out.lines().any(|line| line == path.as_str());
        Ok(Some(paths.iter().filter(absent).cloned().collect()))
    }

    /// Names the sockets of `gpg-agent` on the device, if the failure of an
    /// encrypted save over REST can come from one. It removes none: the socket
    /// can belong to another person or program.
    fn name_agent_sockets(&self, call: &Call, mut problem: Problem) -> Problem {
        if problem.message != bigip_driver_rest::LEFT_SOCKET {
            return problem;
        }
        let Some(shell) = self.shell() else {
            return problem;
        };
        let command = "for s in /root/.gnupg/S.gpg-agent /home/*/.gnupg/S.gpg-agent; do [ ! -S \"$s\" ] || echo \"$s\"; done";
        let Ok(found) = Self::read_shell(&**shell, call, command.into()) else {
            return problem;
        };
        let found: Vec<_> = found
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with('/'))
            .collect();
        if found.is_empty() {
            problem.message = "the encrypted UCS save did not succeed, and the device gives no cause. There is no socket of gpg-agent in a home folder, which is the known cause".into();
            return problem;
        }
        problem.code = "bigip.artefact.agent-socket".into();
        problem.message = format!(
            "the encrypted UCS save over REST did not succeed: an earlier encrypted save over tmsh left {}, which stops it. Remove it, and then save again",
            found.join(" and ")
        );
        problem
    }

    /// Removes files that a command of this session made.
    fn discard(&self, call: &Call, paths: &[String]) -> Result<(), FileError> {
        let Some(shell) = self.shell().filter(|_| !paths.is_empty()) else {
            return Ok(());
        };
        let quoted: Vec<String> = paths.iter().map(|path| quote(path)).collect();
        let command = format!("rm -f -- {}", quoted.join(" "));
        Self::run_shell(&**shell, call, &ShellRequest::new(command))
            .map(drop)
            .map_err(|mut problem| {
                let paths = paths.join(" or ");
                problem.message = format!(
                    "{}; the artefact was made, but {paths} can still be on the device and needs a clean-up",
                    problem.message
                );
                never(problem.target(paths))
            })
    }

    /// Removes a partial or wrong file after a failed upload. If the removal
    /// fails too, the problem names the file, which needs a clean-up.
    fn clean_up(&self, call: &Call, file: &DeviceFile, problem: Problem) -> Problem {
        if problem.delivery == Delivery::NotSent && problem.code != "bigip.file.digest" {
            return problem;
        }
        if self.delete(call, file).is_ok() {
            return problem;
        }
        let mut problem = problem.target(file.path.to_string());
        problem.message = format!(
            "{}; the partial file {} is still on the device and needs a clean-up",
            problem.message, file.path
        );
        problem
    }
}

#[cfg(test)]
mod tests;
