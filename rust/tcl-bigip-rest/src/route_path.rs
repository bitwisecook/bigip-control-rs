// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Origin-relative route templates and iControl REST URI encoding.

use std::fmt::Write as _;

pub(crate) fn bind_path(path: &str, parameters: &[&str]) -> Result<EndpointPath, PathError> {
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

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum PathError {
    #[error("route arguments do not match the endpoint template")]
    ParameterCount,
    #[error("invalid BIG-IP route argument")]
    InvalidParameter,
    #[error("catalog entry does not resolve to an origin-relative management path")]
    InvalidPath,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EndpointPath(String);

impl EndpointPath {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Replace the query with encoded native option names and values.
    #[must_use]
    pub fn with_query(&self, pairs: &[(&str, &str)]) -> Self {
        let path = self
            .0
            .split_once('?')
            .map_or(self.as_str(), |(path, _)| path);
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
