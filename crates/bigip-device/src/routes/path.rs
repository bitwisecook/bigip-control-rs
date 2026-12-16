// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Route templates relative to the origin, and iControl REST URI encoding.

use std::fmt::{self, Write as _};
use std::sync::LazyLock;

/// Returns the path for a template from the v21 catalogue.
///
/// This reads only an index of the paths, so a browser build can use it without
/// the full catalogue.
///
/// # Errors
/// Returns an error if the template is not in the catalogue, the number of
/// values is wrong, or a segment is not valid.
pub fn bind_catalogued(template: &str, parameters: &[&str]) -> Result<EndpointPath, PathError> {
    static TEMPLATES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        include_str!(concat!(env!("OUT_DIR"), "/v21-paths.txt"))
            .lines()
            .collect()
    });
    if TEMPLATES.binary_search(&template).is_err() {
        return Err(PathError::UnknownRoute);
    }
    bind_path(template, parameters)
}

/// Returns the path for a template that is not in the catalogue.
///
/// Use it for a route of a different release or of a module that the catalogue
/// does not have. The encoding is the same as for a catalogued route, but
/// nothing shows that the route exists.
///
/// # Errors
/// Returns an error if the template is not below `/mgmt`, the number of values
/// is wrong, or a segment is not valid.
pub fn bind_uncatalogued(template: &str, parameters: &[&str]) -> Result<EndpointPath, PathError> {
    bind_path(template, parameters)
}

pub(super) fn bind_path(path: &str, parameters: &[&str]) -> Result<EndpointPath, PathError> {
    let template = path.strip_prefix("/mgmt/").ok_or(PathError::InvalidPath)?;
    let mut values = parameters.iter();
    let segments: Result<Vec<_>, _> = template
        .split('/')
        .map(|part| {
            if part.starts_with(['{', '<']) {
                let value = values.next().ok_or(PathError::ParameterCount)?;
                encode_parameter(value)
            } else if matches!(part, "" | "." | "..")
                || !part.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b':')
                })
            {
                Err(PathError::InvalidPath)
            } else {
                Ok(part.to_owned())
            }
        })
        .collect();
    let path = format!("/mgmt/{}", segments?.join("/"));
    if values.next().is_some() {
        return Err(PathError::ParameterCount);
    }
    Ok(EndpointPath(path))
}

fn encode_parameter(value: &str) -> Result<String, PathError> {
    let relative = value.strip_prefix('/').unwrap_or(value);
    if value.contains('\\')
        || value.chars().any(char::is_control)
        || (!value.starts_with('/') && value.contains('/'))
        || relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(PathError::InvalidParameter);
    }
    Ok(encode_component(value, value.starts_with('/')))
}

#[derive(Clone, Copy, Debug, thiserror::Error, Eq, PartialEq)]
#[non_exhaustive]
pub enum PathError {
    #[error("route arguments do not match the endpoint template")]
    ParameterCount,
    #[error("invalid BIG-IP route argument")]
    InvalidParameter,
    #[error("catalog entry does not resolve to an origin-relative management path")]
    InvalidPath,
    #[error("route is not in the v21 catalogue")]
    UnknownRoute,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EndpointPath(String);

impl fmt::Display for EndpointPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl EndpointPath {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the endpoint with the statistics of this one, without the query.
    #[must_use]
    pub fn stats(&self) -> Self {
        self.below("stats")
    }

    /// Returns the endpoint with the fields of a new resource and their defaults,
    /// without the query. Only a collection has one.
    #[must_use]
    pub fn example(&self) -> Self {
        self.below("example")
    }

    /// Returns the endpoint that answers when the service of this one is ready,
    /// without the query. Only a collection has one.
    #[must_use]
    pub fn available(&self) -> Self {
        self.below("available")
    }

    fn below(&self, name: &str) -> Self {
        Self(format!("{}/{name}", self.path()))
    }

    fn path(&self) -> &str {
        self.0.split_once('?').map_or(&self.0, |(path, _)| path)
    }

    /// Replaces the query with these option names and values, and encodes them.
    #[must_use]
    pub fn with_query(&self, pairs: &[(&str, &str)]) -> Self {
        let path = self.path();
        if pairs.is_empty() {
            return Self(path.to_owned());
        }
        let query = pairs
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}={}",
                    encode_component(key, false),
                    encode_component(value, false)
                )
            })
            .collect::<Vec<_>>()
            .join("&");
        Self(format!("{path}?{query}"))
    }
}

pub(crate) fn encode_component(value: &str, qualified_name: bool) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte == b'/' && qualified_name {
            encoded.push('~');
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    if matches!(encoded.as_str(), "." | "..") {
        return encoded.replace('.', "%2E");
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_catalogued_templates_bind() {
        const POOL: &str = "/mgmt/tm/ltm/pool/{resource-id}";
        let path = bind_catalogued(POOL, &["/Common/web"]).unwrap();
        assert_eq!(path.as_str(), "/mgmt/tm/ltm/pool/~Common~web");
        assert_eq!(
            bind_catalogued("/mgmt/tm/ltm/no-such-route", &[]),
            Err(PathError::UnknownRoute)
        );
        assert_eq!(bind_catalogued(POOL, &[]), Err(PathError::ParameterCount));
    }

    #[test]
    fn an_uncatalogued_template_has_the_same_rules() {
        let path = bind_uncatalogued("/mgmt/tm/new/thing/{id}/part", &["/Common/a b"]).unwrap();
        assert_eq!(path.as_str(), "/mgmt/tm/new/thing/~Common~a%20b/part");
        for (template, parameters, error) in [
            (
                "https://other.test/mgmt/tm",
                &[][..],
                PathError::InvalidPath,
            ),
            ("/tmui/login.jsp", &[], PathError::InvalidPath),
            ("/mgmt/tm/../shared", &[], PathError::InvalidPath),
            ("/mgmt/tm/ltm?x=1", &[], PathError::InvalidPath),
            ("/mgmt/tm/{id}", &[], PathError::ParameterCount),
            ("/mgmt/tm/{id}", &["a/../b"], PathError::InvalidParameter),
        ] {
            assert_eq!(bind_uncatalogued(template, parameters), Err(error));
        }
    }

    #[test]
    fn a_suffix_replaces_the_query() {
        let pools = bind_catalogued("/mgmt/tm/ltm/pool", &[])
            .unwrap()
            .with_query(&[("$top", "1")]);
        assert_eq!(pools.stats().as_str(), "/mgmt/tm/ltm/pool/stats");
        assert_eq!(pools.example().as_str(), "/mgmt/tm/ltm/pool/example");
        assert_eq!(pools.available().as_str(), "/mgmt/tm/ltm/pool/available");
    }
}
