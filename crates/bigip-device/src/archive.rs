// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only views of the configuration in BIG-IP archives.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    str::FromStr,
};

use bigip_archive::{
    UcsError, decrypt_if_encrypted, is_pgp_bytes,
    ucs::{ConfigMember, config_members, ucs_to_scf},
};
use bigip_archive_input::{PassphraseOptions, resolve_passphrase};
use bigip_conf_tree::{
    model::{BigipPoolMember, ModelObject},
    parser::{helpers::parse_property_occurrences, parse_bigip_conf},
    value::{Address, Destination, Endpoint, Folder, ListItemValue, Port, RouteDomain},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use bigip_model::lifecycle::{Kind, ObjectId, Observation};

use crate::managed::MonitorPolicy;

const INPUT_LIMIT: u64 = 256 * 1024 * 1024;
const CONFIG_LIMIT: u64 = 32 * 1024 * 1024;
pub(crate) const EXPANDED_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Scf,
    Ucs,
    Qkview,
}

/// A name that is not the name of an archive format.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("an archive format is scf, ucs or qkview")]
pub struct FormatError;

impl FromStr for Format {
    type Err = FormatError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "scf" => Ok(Self::Scf),
            "ucs" => Ok(Self::Ucs),
            "qkview" => Ok(Self::Qkview),
            _ => Err(FormatError),
        }
    }
}

/// Returns options that never ask a person, because a library call can run in a
/// service without a terminal.
#[must_use]
pub fn without_prompt(passphrase: Option<String>) -> PassphraseOptions {
    PassphraseOptions {
        explicit: passphrase,
        allow_prompt: false,
        ..PassphraseOptions::default()
    }
}

#[derive(Debug, Serialize)]
pub struct Provenance {
    pub format: Format,
    pub path: PathBuf,
    pub sha256: String,
    pub members: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("cannot read the archive {}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("snapshot size exceeds its input limit")]
    Size,
    #[error("configuration is not UTF-8")]
    Encoding(#[from] std::str::Utf8Error),
    #[error("the files in the archive are not readable")]
    Files(#[source] std::io::Error),
    #[error("the in-memory reader requires a decrypted UCS snapshot")]
    EncryptedUcs,
    #[error(transparent)]
    Container(#[from] UcsError),
}

/// The configuration files of an archive, and where they came from.
pub struct ArchiveSnapshot {
    pub provenance: Provenance,
    pub sources: Vec<ConfigMember>,
}

/// Configuration text can contain secrets, so it is not in the output.
impl fmt::Debug for ArchiveSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveSnapshot")
            .field("provenance", &self.provenance)
            .finish_non_exhaustive()
    }
}

impl ArchiveSnapshot {
    /// Opens an archive of the given format.
    ///
    /// The path and the digest identify the archive. The time of the file does
    /// not, because it is not a time from the appliance.
    ///
    /// # Errors
    /// Returns an error if the archive is unreadable, too large, malformed or
    /// not supported.
    pub fn open(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<Self, Error> {
        Self::decode(path, &read_file(path, format)?, format, Some(passphrase))
    }

    /// Returns all the configuration text in an archive.
    ///
    /// [`Self::sources`] contains only the files with traffic objects. This
    /// text also contains the base, user and script files, and the BIG-IP
    /// definitions if the archive has them.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::open`].
    pub fn all_text(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<String, Error> {
        Ok(contents_of_file(path, format, passphrase)?.text)
    }

    /// Parses an archive in memory. It opens no file and starts no decryption
    /// program.
    ///
    /// # Errors
    /// Returns an error if the archive is too large, is encrypted or is not valid.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, Error> {
        Self::decode(Path::new("memory"), bytes, format, None)
    }

    fn decode(
        path: &Path,
        bytes: &[u8],
        format: Format,
        passphrase: Option<&PassphraseOptions>,
    ) -> Result<Self, Error> {
        if bytes.len() as u64 > input_limit(format) {
            return Err(Error::Size);
        }
        let sources = if format == Format::Scf {
            vec![ConfigMember {
                path: "snapshot.scf".into(),
                partition: "Common".into(),
                source: std::str::from_utf8(bytes)?.to_owned(),
            }]
        } else {
            let archive = decrypted(bytes, format, passphrase)?;
            config_members(&archive, CONFIG_LIMIT, EXPANDED_LIMIT)?
        };
        let members = if format == Format::Scf {
            Vec::new()
        } else {
            sources.iter().map(|member| member.path.clone()).collect()
        };
        Ok(Self {
            provenance: Provenance {
                format,
                path: path.to_owned(),
                sha256: hex::encode(Sha256::digest(bytes)),
                members,
            },
            sources,
        })
    }
}

/// All the configuration text of an archive, and the archive that it is from.
pub(crate) struct Contents {
    pub text: String,
    /// The gzip-tar file, without encryption. An SCF is only text.
    pub archive: Option<Vec<u8>>,
}

pub(crate) fn contents_of_file(
    path: &Path,
    format: Format,
    passphrase: &PassphraseOptions,
) -> Result<Contents, Error> {
    contents(&read_file(path, format)?, format, Some(passphrase))
}

pub(crate) fn contents(
    bytes: &[u8],
    format: Format,
    passphrase: Option<&PassphraseOptions>,
) -> Result<Contents, Error> {
    if bytes.len() as u64 > input_limit(format) {
        return Err(Error::Size);
    }
    if format == Format::Scf {
        return Ok(Contents {
            text: std::str::from_utf8(bytes)?.to_owned(),
            archive: None,
        });
    }
    let archive = decrypted(bytes, format, passphrase)?;
    // The conversion has no size limits, so this call refuses a bad archive
    // first.
    config_members(&archive, CONFIG_LIMIT, EXPANDED_LIMIT)?;
    Ok(Contents {
        text: ucs_to_scf(&archive, false)?,
        archive: Some(archive.into_owned()),
    })
}

fn read_file(path: &Path, format: Format) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let read_error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    let metadata = std::fs::metadata(path).map_err(read_error)?;
    if !metadata.is_file() {
        return Err(read_error(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "expected a regular configuration snapshot file",
        )));
    }
    let limit = input_limit(format);
    if metadata.len() > limit {
        return Err(Error::Size);
    }
    File::open(path)
        .map_err(read_error)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    Ok(bytes)
}

fn decrypted<'a>(
    bytes: &'a [u8],
    format: Format,
    passphrase: Option<&PassphraseOptions>,
) -> Result<Cow<'a, [u8]>, Error> {
    if format != Format::Ucs || !is_pgp_bytes(bytes) {
        return Ok(Cow::Borrowed(bytes));
    }
    let passphrase = passphrase.ok_or(Error::EncryptedUcs)?;
    let provider = || resolve_passphrase(passphrase);
    let archive = decrypt_if_encrypted(bytes, &provider, "UCS snapshot")?;
    Ok(Cow::Owned(archive))
}

const fn input_limit(format: Format) -> u64 {
    match format {
        Format::Scf => CONFIG_LIMIT,
        Format::Ucs | Format::Qkview => INPUT_LIMIT,
    }
}

pub struct ArchiveDriver {
    provenance: Provenance,
    /// The definitions of each name. A name with two definitions is ambiguous,
    /// unless it is a DNS name with two record types.
    objects: BTreeMap<(Kind, String), Vec<SnapshotObject>>,
}

impl fmt::Debug for ArchiveDriver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveDriver")
            .field("provenance", &self.provenance)
            .field("objects", &self.objects.len())
            .finish_non_exhaustive()
    }
}

struct SnapshotObject {
    object: ModelObject,
    members_block: MembersBlock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MembersBlock {
    Unknown,
    Empty,
    Entries,
}

pub(crate) fn members_block(body: &str) -> MembersBlock {
    let properties = parse_property_occurrences(body);
    let mut members = properties
        .iter()
        .filter(|property| property.key == "members");
    let Some(value) = members.next() else {
        return MembersBlock::Unknown;
    };
    if members.next().is_some() {
        return MembersBlock::Unknown;
    }
    let Some(contents) = value
        .value
        .strip_prefix('{')
        .and_then(|block| block.strip_suffix('}'))
    else {
        return MembersBlock::Unknown;
    };
    if contents.trim().is_empty() {
        MembersBlock::Empty
    } else {
        MembersBlock::Entries
    }
}

impl ArchiveDriver {
    /// Opens a read-only archive for an estate preview.
    ///
    /// # Errors
    /// Returns an error if the archive is unreadable, too large, malformed or
    /// not supported.
    pub fn open(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<Self, Error> {
        Ok(Self::from_snapshot(ArchiveSnapshot::open(
            path, format, passphrase,
        )?))
    }

    /// Makes an index of an SCF, a decrypted UCS or a `QKView` that is in
    /// memory.
    ///
    /// # Errors
    /// Returns an error if the archive is too large, is encrypted or is not valid.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, Error> {
        Ok(Self::from_snapshot(ArchiveSnapshot::from_bytes(
            bytes, format,
        )?))
    }

    fn from_snapshot(
        ArchiveSnapshot {
            provenance,
            sources,
        }: ArchiveSnapshot,
    ) -> Self {
        let mut driver = Self {
            provenance,
            objects: BTreeMap::new(),
        };
        for member in sources {
            driver.add(&member.source, &member.partition);
        }
        driver
    }

    fn add(&mut self, source: &str, partition: &str) {
        let config = parse_bigip_conf(source, partition);
        let member_blocks = config
            .generic_objects
            .iter()
            .filter(|(_, row)| row.module == "ltm" && row.object_type == "pool")
            .map(|(_, row)| (row.identifier.as_str(), members_block(&row.body)))
            .collect::<BTreeMap<_, _>>();
        for row in config.objects {
            let Some(kind) = model_kind(&row.object, row.table_name) else {
                continue;
            };
            let members_block = member_blocks
                .get(row.full_path.as_str())
                .copied()
                .unwrap_or(MembersBlock::Unknown);
            self.objects
                .entry((kind, row.full_path))
                .or_default()
                .push(SnapshotObject {
                    object: row.object,
                    members_block,
                });
        }
    }

    #[must_use]
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// Returns the paths of the supported objects. An object with two
    /// definitions is not in the result.
    pub fn inventory(&self) -> impl Iterator<Item = (Kind, &str)> {
        self.objects
            .iter()
            .filter(|(_, definitions)| definitions.len() == 1)
            .map(|((kind, path), _)| (*kind, path.as_str()))
    }

    fn find(&self, id: &ObjectId, desired: &Value) -> Option<&SnapshotObject> {
        let definitions = self.objects.get(&(id.kind, id.name.clone()))?;
        if let [object] = definitions.as_slice() {
            return Some(object);
        }
        let wanted = desired["record_type"].as_str()?;
        let mut matching = definitions.iter().filter(|definition| {
            record_type(&definition.object).is_some_and(|found| found.eq_ignore_ascii_case(wanted))
        });
        matching.next().filter(|_| matching.next().is_none())
    }

    /// Reads only the fields in a plan.
    ///
    /// If a field is missing or not supported, the result is `Unknown`. An
    /// observation from an archive cannot authorise a write.
    ///
    /// BIG-IP DNS can have one name for many record types. The `record_type` in
    /// `desired` then selects the object, and without it the result is
    /// `Unknown`.
    #[must_use]
    pub fn observe(&self, id: &ObjectId, desired: &Value) -> Observation {
        let Some(fields) = desired.as_object().filter(|fields| !fields.is_empty()) else {
            return Observation::Unknown;
        };
        let Some(object) = self.find(id, desired) else {
            return Observation::Unknown;
        };
        if !id.is_qualified() {
            return Observation::Unknown;
        }
        let implicit_empty_rules = self.provenance.format != Format::Qkview;
        let projected: Option<serde_json::Map<_, _>> = fields
            .keys()
            .map(|key| {
                project(
                    &object.object,
                    key,
                    implicit_empty_rules,
                    object.members_block,
                )
                .map(|value| (key.clone(), value))
            })
            .collect();
        projected.map_or(Observation::Unknown, |fields| Observation::Present {
            value: Value::Object(fields),
            revision: format!("archive:{}", self.provenance.sha256),
            owner: None,
            restorable: false,
        })
    }
}

pub(crate) fn model_kind(object: &ModelObject, table: &str) -> Option<Kind> {
    Some(match object {
        ModelObject::Rule(_) => Kind::Rule,
        ModelObject::VirtualServer(_) => Kind::Virtual,
        ModelObject::Pool(_) => Kind::Pool,
        ModelObject::Monitor(_) if table == "monitors" => Kind::Monitor,
        ModelObject::GtmPool(_) => Kind::DnsPool,
        ModelObject::GtmWideip(_) => Kind::WideIp,
        _ => return None,
    })
}

fn record_type(object: &ModelObject) -> Option<&str> {
    match object {
        ModelObject::GtmPool(pool) => Some(&pool.record_type),
        ModelObject::GtmWideip(wide_ip) => Some(&wide_ip.record_type),
        _ => None,
    }
    .filter(|record_type| !record_type.is_empty())
    .map(String::as_str)
}

pub(crate) fn project(
    object: &ModelObject,
    key: &str,
    implicit_empty_rules: bool,
    members_block: MembersBlock,
) -> Option<Value> {
    match (object, key) {
        (ModelObject::Rule(rule), "apiAnonymous") if !rule.source.is_empty() => {
            Some(json!(rule.source))
        }
        (ModelObject::VirtualServer(virtual_server), "destination") => virtual_server
            .listener_endpoint()
            .map(|endpoint| json!(endpoint)),
        (ModelObject::VirtualServer(virtual_server), "rules")
            if implicit_empty_rules || !virtual_server.rules.is_empty() =>
        {
            virtual_server
                .rule_paths()
                .ok()
                .map(|paths| json!(paths.iter().map(ToString::to_string).collect::<Vec<_>>()))
        }
        (ModelObject::VirtualServer(virtual_server), "pool") => virtual_server
            .default_pool_path()
            .ok()
            .map(|path| json!(path.map(|path| path.to_string()))),
        (ModelObject::Pool(pool), "monitor_policy") => pool
            .monitor
            .parse::<MonitorPolicy>()
            .ok()
            .map(|policy| policy.projection()),
        (ModelObject::Pool(pool), key @ ("members" | "member_endpoints")) => {
            project_pool_members(&pool.members, members_block, key)
        }
        (ModelObject::Monitor(monitor), "type") if !monitor.monitor_type.is_empty() => {
            Some(json!(monitor.monitor_type))
        }
        (ModelObject::Monitor(monitor), "interval") => monitor
            .interval
            .parse::<u64>()
            .ok()
            .map(|value| json!(value)),
        (ModelObject::Monitor(monitor), "timeout") => monitor
            .timeout
            .parse::<u64>()
            .ok()
            .map(|value| json!(value)),
        (ModelObject::GtmPool(pool), "members") if !pool.members.is_empty() => Some(json!(
            pool.members
                .iter()
                .map(|row| row.name.as_str())
                .collect::<Vec<_>>()
        )),
        (ModelObject::GtmWideip(wide_ip), "pools") if !wide_ip.pools.is_empty() => {
            Some(json!(wide_ip.pools))
        }
        (object, "record_type") => {
            record_type(object).map(|record_type| json!(record_type.to_ascii_uppercase()))
        }
        _ => None,
    }
}

fn project_pool_members(
    members: &bigip_conf_tree::value::BigipList,
    block: MembersBlock,
    key: &str,
) -> Option<Value> {
    if block == MembersBlock::Empty {
        return members.is_empty().then(|| json!([]));
    }
    if block != MembersBlock::Entries || members.is_empty() {
        return None;
    }
    let mut names = BTreeSet::new();
    let projection = members.iter().map(|item| {
        let ListItemValue::PoolMember(member) = item else {
            return None;
        };
        if !names.insert(member.name.as_str()) {
            return None;
        }
        if key == "members" {
            return Endpoint::parse(&member.name)
                .ok()
                .map(|endpoint| json!(endpoint));
        }
        Some(json!({"name": member.name, "endpoint": pool_member_endpoint(member)}))
    });
    projection.collect::<Option<Vec<_>>>().map(Value::Array)
}

fn pool_member_endpoint(member: &BigipPoolMember) -> Option<Endpoint> {
    let literal = Destination::parse(&member.name).ok();
    let mut address = member.address.clone().or_else(|| {
        let address = &literal.as_ref()?.address;
        matches!(address, Address::Ip(_)).then(|| address.clone())
    })?;
    let scoped_domain = match &mut address {
        Address::Ip(ip) => ip.route_domain.take().map(RouteDomain::new),
        Address::Fqdn(_) => None,
    };
    let folder = member
        .name
        .rsplit_once('/')
        .and_then(|(path, _)| Folder::parse(path).ok());
    let route_domain = scoped_domain.or_else(|| literal.as_ref()?.route_domain.clone());
    let port = if member.field_offsets.contains_key("port") {
        u16::try_from(member.port).ok()
    } else if let Some(literal) = literal {
        (!literal.port.spelling.is_empty()).then_some(literal.port.port)
    } else {
        let name = member.name.rsplit('/').next()?;
        match name.rsplit_once(':') {
            Some((_, port)) => Some(Port::parse(port).ok()?.port),
            None => None,
        }
    };
    Some(Endpoint {
        address,
        folder,
        route_domain,
        port,
    })
}
