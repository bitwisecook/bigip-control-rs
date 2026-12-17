// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use bigip_model::object::Kind;

use crate::{
    api::Api,
    appliance::Appliance,
    http::{HeaderMap, Method},
    managed::ReadError,
    transport::Transport,
};

use super::{
    CERTIFICATE, CIPHER_GROUP, CIPHER_RULE, CLIENT_SSL, Certificate, Certificates, KeyAlgorithm,
    PublicKey, SERVER_SSL, Side, Unread, object_path,
    profiles::{Configuration, Group, Profile},
    reason, time,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CertificateFile {
    full_path: String,
    #[serde(flatten)]
    first: Description,
    #[serde(default, rename = "bundleCertificatesReference")]
    bundle: Bundle,
}

#[derive(Default, Deserialize)]
struct Bundle {
    #[serde(default)]
    items: Vec<Description>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Description {
    #[serde(default)]
    subject: String,
    #[serde(default)]
    issuer: String,
    expiration_date: i64,
    key_type: String,
    certificate_key_size: u32,
    certificate_key_curve_name: Option<String>,
    fingerprint: Option<String>,
}

pub(super) fn certificates<T: Transport>(device: &Appliance<T>) -> Result<Certificates, ReadError> {
    let (_, items) = device.on_same_device(CERTIFICATE, || {
        read_collection(device.api(), &CERTIFICATE.into())
    })?;
    let mut result = Certificates::default();
    for item in items {
        let path = item["fullPath"].as_str().unwrap_or_default().to_owned();
        match certificate_file(item) {
            Ok(found) => result.certificates.extend(found),
            Err(error) => result.unread.push(Unread {
                path,
                reason: reason(&error),
            }),
        }
    }
    result
        .certificates
        .sort_by_cached_key(|found| (found.path.to_string(), found.position));
    Ok(result)
}

/// BIG-IP describes the first certificate in the object. The list of a bundle
/// can have it again, and the fingerprint shows that.
fn certificate_file(item: Value) -> Result<Vec<Certificate>, ReadError> {
    let file: CertificateFile = decode(item)?;
    let path = object_path(&file.full_path)?;
    let first = file.first.fingerprint.clone();
    let others = file
        .bundle
        .items
        .into_iter()
        .filter(|other| first.is_none() || other.fingerprint != first);
    std::iter::once(file.first)
        .chain(others)
        .enumerate()
        .map(|(index, found)| {
            Ok(Certificate {
                path: path.clone(),
                position: index + 1,
                subject: found.subject,
                issuer: found.issuer,
                expires: time(found.expiration_date).ok_or_else(|| {
                    ReadError::invalid("certificate", "the expiry date is out of range")
                })?,
                key: PublicKey {
                    algorithm: KeyAlgorithm::from(found.key_type.as_str()),
                    bits: found.certificate_key_size,
                    curve: found
                        .certificate_key_curve_name
                        .filter(|curve| curve != "none"),
                },
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileItem {
    full_path: String,
    defaults_from: Option<String>,
    ciphers: Option<String>,
    cipher_group: Option<String>,
    #[serde(default)]
    tm_options: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupItem {
    full_path: String,
    #[serde(default)]
    allow: Vec<RuleReference>,
    #[serde(default)]
    require: Vec<RuleReference>,
    #[serde(default)]
    exclude: Vec<RuleReference>,
}

#[derive(Deserialize)]
struct RuleReference {
    name: String,
    partition: Option<String>,
}

impl RuleReference {
    fn path(&self) -> String {
        match &self.partition {
            _ if self.name.starts_with('/') => self.name.clone(),
            Some(partition) => format!("/{partition}/{}", self.name),
            None => format!("/Common/{}", self.name),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleItem {
    full_path: String,
    #[serde(default)]
    dh_groups: String,
}

pub(super) fn profiles<T: Transport>(device: &Appliance<T>) -> Result<Configuration, ReadError> {
    let (_, configuration) = device.on_same_device("SSL profiles", || {
        let mut configuration = Configuration::default();
        for (side, kind) in [(Side::Client, CLIENT_SSL), (Side::Server, SERVER_SSL)] {
            for item in items::<ProfileItem, T>(device, kind)? {
                let profile = Profile {
                    parent: item.defaults_from.filter(|parent| parent != "none"),
                    ciphers: item.ciphers,
                    cipher_group: Some(item.cipher_group.unwrap_or_else(|| "none".into())),
                    options: Some(item.tm_options),
                };
                configuration
                    .profiles
                    .insert((side, item.full_path), profile);
            }
        }
        for item in items::<GroupItem, T>(device, CIPHER_GROUP)? {
            let paths = |rules: Vec<RuleReference>| rules.iter().map(RuleReference::path).collect();
            let group = Group {
                allow: paths(item.allow),
                require: paths(item.require),
                exclude: paths(item.exclude),
            };
            configuration.groups.insert(item.full_path, group);
        }
        for item in items::<RuleItem, T>(device, CIPHER_RULE)? {
            configuration.rules.insert(item.full_path, item.dh_groups);
        }
        Ok::<_, ReadError>(configuration)
    })?;
    Ok(configuration)
}

fn items<I: DeserializeOwned, T: Transport>(
    device: &Appliance<T>,
    kind: &str,
) -> Result<Vec<I>, ReadError> {
    read_collection(device.api(), &kind.into())?
        .into_iter()
        .map(decode)
        .collect()
}

fn decode<I: DeserializeOwned>(item: Value) -> Result<I, ReadError> {
    serde_json::from_value(item).map_err(|error| ReadError::invalid("configuration", error))
}

const PAGE: usize = 500;

/// Asks for each page by number, so that each request expands the
/// subcollections. A page without them looks the same as pools that have no
/// members.
fn read_collection<T: Transport>(api: &Api<T>, kind: &Kind) -> Result<Vec<Value>, ReadError> {
    let unreadable = |reason: String| ReadError::invalid("configuration", reason);
    let words: Vec<_> = kind.as_str().split(' ').collect();
    let last = words.last().copied().unwrap_or_default();
    let state = format!("tm:{}:{last}collectionstate", words.join(":"));
    let mut items: Vec<Value> = vec![];
    loop {
        let path = format!(
            "/mgmt/tm/{}?expandSubcollections=true&%24top={PAGE}&%24skip={}",
            kind.as_str().replace(' ', "/"),
            items.len()
        );
        let is_page = |value: &Value| value["kind"] == state;
        let reply = api.json(Method::GET, &path, None, HeaderMap::new(), is_page)?;
        let mut reply = reply.into_body();
        let page = match reply.get_mut("items").map(Value::take) {
            Some(Value::Array(page)) => page,
            None => vec![],
            Some(_) => return Err(unreadable(format!("{kind}: a page has no list of items"))),
        };
        // Without this test, a device that ignores `$skip` never stops.
        if page.first().is_some_and(|first| items.contains(first)) {
            return Err(unreadable(format!("{kind}: the same page came again")));
        }
        let count = page.len();
        items.extend(page);
        match reply["totalItems"].as_u64() {
            Some(total) if items.len() as u64 == total => return Ok(items),
            Some(total) if count > 0 && (items.len() as u64) < total => {}
            None if count < PAGE => return Ok(items),
            None => {}
            _ => return Err(unreadable(format!("{kind}: the pages do not add up"))),
        }
    }
}
