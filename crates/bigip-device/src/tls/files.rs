// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads the certificate files in an archive.
//!
//! A saved configuration has only the path of each certificate file. Thus the
//! facts about a certificate come from the file.

use std::{collections::BTreeMap, io::Read as _};

use x509_parser::{
    certificate::X509Certificate,
    der_parser::asn1_rs::{FromDer as _, Integer},
    objects::{oid_registry, oid2abbrev},
    pem::Pem,
    public_key::PublicKey as ParsedKey,
    x509::{SubjectPublicKeyInfo, X509Name},
};

use crate::{
    archive::{EXPANDED_LIMIT, Error},
    managed::ReadError,
};

use super::{Certificate, KeyAlgorithm, PublicKey, object_path, reason, time};

const FILE_LIMIT: u64 = 16 * 1024 * 1024;

/// The certificate files of an archive, by the last two parts of their paths.
///
/// An archive and its configuration can have different folders for the same
/// file, but these parts agree: `certificate_d/:Common:www.crt_60405_1`.
#[derive(Debug, Default)]
pub(super) struct Files(BTreeMap<String, Vec<u8>>);

impl Files {
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.0.get(&last_parts(path)?).map(Vec::as_slice)
    }
}

fn last_parts(path: &str) -> Option<String> {
    let (folders, file) = path.rsplit_once('/')?;
    let folder = folders.rsplit('/').next()?;
    Some(format!("{folder}/{file}"))
}

pub(super) fn certificate_files(archive: &[u8]) -> Result<Files, ReadError> {
    let invalid = |source: std::io::Error| ReadError::Archive(Error::Files(source));
    let expanded = flate2::read::MultiGzDecoder::new(archive).take(EXPANDED_LIMIT);
    let mut archive = tar::Archive::new(expanded);
    let mut files = BTreeMap::new();
    for entry in archive.entries().map_err(invalid)? {
        let mut entry = entry.map_err(invalid)?;
        let key = entry
            .path()
            .map_err(invalid)?
            .to_str()
            .and_then(last_parts)
            .filter(|key| key.starts_with("certificate_d/") || key.starts_with("ssl.crt/"));
        let Some(key) = key.filter(|_| entry.header().entry_type().is_file()) else {
            continue;
        };
        if entry.size() > FILE_LIMIT {
            return Err(ReadError::Archive(Error::Size));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(invalid)?;
        files.insert(key, bytes);
    }
    Ok(Files(files))
}

/// Returns each certificate in a PEM file, or the reason that it is not
/// readable.
pub(super) fn certificates(path: &str, file: &[u8]) -> Result<Vec<Certificate>, String> {
    let path = object_path(path).map_err(|error| reason(&error))?;
    let mut found = Vec::new();
    for block in Pem::iter_from_buffer(file) {
        let block = block.map_err(|error| reason(&error))?;
        if !block.label.ends_with("CERTIFICATE") {
            continue;
        }
        let parsed = block.parse_x509().map_err(|error| reason(&error))?;
        found.push(Certificate {
            path: path.clone(),
            position: found.len() + 1,
            subject: name(parsed.subject()),
            issuer: name(parsed.issuer()),
            expires: time(parsed.validity().not_after.timestamp())
                .ok_or("the expiry date is out of range")?,
            key: key(&parsed),
        });
    }
    if found.is_empty() {
        return Err("the file has no PEM certificate".into());
    }
    Ok(found)
}

/// BIG-IP writes the last part of the name first, and does not escape a comma
/// in a value.
fn name(name: &X509Name<'_>) -> String {
    let mut parts: Vec<String> = name
        .iter_attributes()
        .map(|attribute| {
            let key = oid2abbrev(attribute.attr_type(), oid_registry())
                .map_or_else(|_| attribute.attr_type().to_id_string(), str::to_owned);
            let value = attribute.as_str().map_or_else(
                |_| attribute.as_slice().escape_ascii().to_string(),
                str::to_owned,
            );
            format!("{key}={value}")
        })
        .collect();
    parts.reverse();
    parts.join(",")
}

fn key(certificate: &X509Certificate<'_>) -> PublicKey {
    let info = certificate.public_key();
    let bits = |bits: usize| u32::try_from(bits).unwrap_or(u32::MAX);
    match info.parsed() {
        Ok(ParsedKey::RSA(key)) => PublicKey {
            algorithm: KeyAlgorithm::Rsa,
            bits: bits(key.key_size()),
            curve: None,
        },
        Ok(ParsedKey::EC(point)) => {
            let (curve, size) = curve(info).unwrap_or_else(|id| (id, point.key_size()));
            PublicKey {
                algorithm: KeyAlgorithm::Ec,
                bits: bits(size),
                curve: Some(curve),
            }
        }
        Ok(ParsedKey::DSA(_)) => PublicKey {
            algorithm: KeyAlgorithm::Dsa,
            bits: bits(dsa_size(info).unwrap_or_default()),
            curve: None,
        },
        _ => PublicKey {
            algorithm: KeyAlgorithm::Other(info.algorithm.algorithm.to_id_string()),
            bits: 0,
            curve: None,
        },
    }
}

/// Returns the BIG-IP name of the curve and the size of its keys. The error is
/// the identifier of a curve that is not in the table.
///
/// The size is not always the size of the point. For example, a point of
/// `secp521r1` has 66 full bytes.
fn curve(info: &SubjectPublicKeyInfo<'_>) -> Result<(String, usize), String> {
    const CURVES: [(&str, &str, usize); 7] = [
        ("1.2.840.10045.3.1.7", "prime256v1", 256),
        ("1.3.132.0.34", "secp384r1", 384),
        ("1.3.132.0.35", "secp521r1", 521),
        ("1.3.132.0.10", "secp256k1", 256),
        ("1.3.36.3.3.2.8.1.1.7", "brainpoolP256r1", 256),
        ("1.3.36.3.3.2.8.1.1.11", "brainpoolP384r1", 384),
        ("1.3.36.3.3.2.8.1.1.13", "brainpoolP512r1", 512),
    ];
    let parameters = info.algorithm.parameters.as_ref();
    let id = parameters
        .and_then(|value| value.as_oid().ok())
        .map_or_default(|id| id.to_id_string());
    CURVES
        .iter()
        .find(|(known, ..)| *known == id)
        .map(|(_, name, size)| ((*name).to_owned(), *size))
        .ok_or(id)
}

/// The size of a DSA key is that of its prime, the first parameter.
fn dsa_size(info: &SubjectPublicKeyInfo<'_>) -> Option<usize> {
    let parameters = info.algorithm.parameters.as_ref()?;
    let (_, prime) = Integer::from_der(parameters.data).ok()?;
    let digits = prime.as_ref();
    let digits = &digits[digits.iter().position(|byte| *byte != 0)?..];
    Some(digits.len() * 8 - digits[0].leading_zeros() as usize)
}
