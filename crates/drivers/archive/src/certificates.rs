// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The facts of the certificates in the files of an archive.
//!
//! A saved configuration has only the path of each certificate file. Thus the
//! facts come from the file. This module writes them in the forms that REST
//! and tmsh give: names in reverse order, the BIG-IP names and sizes of
//! curves, the size of a DSA key from its prime, and the BIG-IP word for the
//! algorithm.

use std::collections::BTreeMap;

use sha2::{Digest as _, Sha256};
use x509_parser::{
    certificate::X509Certificate,
    der_parser::asn1_rs::{FromDer as _, Integer},
    objects::{oid_registry, oid2abbrev},
    pem::Pem,
    public_key::PublicKey as ParsedKey,
    x509::{SubjectPublicKeyInfo, X509Name},
};

use crate::{ConfigSet, Scope};

/// The facts of one certificate, as BIG-IP writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The parts of the name in reverse order, with commas in values not
    /// escaped, such as `CN=www.example.test,O=Example,C=AU`.
    pub subject: String,
    /// The name of the issuer, in the same form.
    pub issuer: String,
    /// The end of the validity, in seconds since 1970.
    pub expires: i64,
    /// The algorithm and the half, such as `rsa-public`.
    pub key_type: String,
    /// The size of the key, in bits.
    pub key_size: u32,
    /// The BIG-IP name of the curve, or `none`.
    pub curve: String,
    /// `SHA256/`, then the digest of the DER bytes in hexadecimal pairs with
    /// colons.
    pub fingerprint: String,
}

/// The certificate files of an archive, by the last two parts of their paths.
///
/// An archive and its configuration can have different folders for the same
/// file, but these parts agree: `certificate_d/:Common:www.crt_60405_1`.
/// `bigip-archive` finds the files and applies the limit on the size of a
/// file.
#[must_use]
pub fn files(set: &ConfigSet) -> BTreeMap<String, Vec<u8>> {
    set.scope(Scope::Certificate)
        .filter_map(|file| Some((last_parts(&file.path)?, file.bytes()?.to_vec())))
        .collect()
}

/// The last two parts of a path, which [`files`] uses as the key.
#[must_use]
pub fn last_parts(path: &str) -> Option<String> {
    let (folders, file) = path.rsplit_once('/')?;
    let folder = folders.rsplit('/').next()?;
    Some(format!("{folder}/{file}"))
}

/// Each certificate in a PEM file, in order.
///
/// # Errors
/// The reason that the file is not readable, such as a file with no PEM
/// certificate.
pub fn read(file: &[u8]) -> Result<Vec<Facts>, String> {
    let mut found = Vec::new();
    for block in Pem::iter_from_buffer(file) {
        let block = block.map_err(|error| error.to_string())?;
        if !block.label.ends_with("CERTIFICATE") {
            continue;
        }
        let parsed = block.parse_x509().map_err(|error| error.to_string())?;
        let (key_type, key_size, curve) = key(&parsed);
        let digest = Sha256::digest(&block.contents);
        let pairs: Vec<String> = digest.iter().map(|byte| format!("{byte:02X}")).collect();
        found.push(Facts {
            subject: name(parsed.subject()),
            issuer: name(parsed.issuer()),
            expires: parsed.validity().not_after.timestamp(),
            key_type,
            key_size,
            curve,
            fingerprint: format!("SHA256/{}", pairs.join(":")),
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

/// The key type, the size and the curve.
fn key(certificate: &X509Certificate<'_>) -> (String, u32, String) {
    let info = certificate.public_key();
    let bits = |bits: usize| u32::try_from(bits).unwrap_or(u32::MAX);
    match info.parsed() {
        Ok(ParsedKey::RSA(key)) => ("rsa-public".into(), bits(key.key_size()), "none".into()),
        Ok(ParsedKey::EC(point)) => {
            let (curve, size) = curve(info).unwrap_or_else(|id| (id, point.key_size()));
            ("ec-public".into(), bits(size), curve)
        }
        Ok(ParsedKey::DSA(_)) => (
            "dsa-public".into(),
            bits(dsa_size(info).unwrap_or_default()),
            "none".into(),
        ),
        _ => (info.algorithm.algorithm.to_id_string(), 0, "none".into()),
    }
}

/// The BIG-IP name of the curve and the size of its keys. The error is the
/// identifier of a curve that is not in the table.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_of_a_curve_is_not_the_size_of_its_point() {
        let file = include_bytes!("../../../../fixtures/tls/p521.crt");
        let found = read(file).unwrap();
        assert_eq!(
            (
                found[0].key_type.as_str(),
                found[0].key_size,
                found[0].curve.as_str()
            ),
            ("ec-public", 521, "secp521r1")
        );
    }

    #[test]
    fn a_file_without_a_certificate_is_not_read() {
        assert_eq!(
            read(b"not a certificate").unwrap_err(),
            "the file has no PEM certificate"
        );
    }

    #[test]
    fn the_last_two_parts_name_a_file() {
        assert_eq!(
            last_parts("/config/filestore/files_d/Common_d/certificate_d/:Common:www.crt_1")
                .as_deref(),
            Some("certificate_d/:Common:www.crt_1")
        );
    }
}
