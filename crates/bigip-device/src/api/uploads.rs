// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Sends files to the file transfer services.

use std::io::Read;

use serde_json::Value;

use crate::{
    http::{
        Method, Request,
        header::{ACCEPT, CONTENT_RANGE, CONTENT_TYPE},
    },
    routes::EndpointPath,
    transport::{self, Transport},
};

use super::{Api, Error};

impl<T: Transport> Api<T> {
    /// Sends `size` bytes from `reader` to a file transfer endpoint in chunks.
    ///
    /// The last part of the endpoint is the name of the file on the appliance,
    /// for example `/mgmt/shared/file-transfer/uploads/{file}`.
    ///
    /// # Errors
    /// Returns an error if the file is empty, the reader ends before `size`
    /// bytes, or a request fails. If a later chunk fails, the appliance has an
    /// incomplete file. Send the file again.
    pub fn upload(
        &self,
        endpoint: &EndpointPath,
        mut reader: impl Read,
        size: u64,
    ) -> Result<(), Error> {
        const CHUNK: u64 = 1024 * 1024;
        if size == 0 {
            return Err(transport::Error::Request("an upload cannot be empty".into()).into());
        }
        let path = endpoint.as_str();
        let mut refreshed = false;
        let mut start = 0;
        while start < size {
            let length = (size - start).min(CHUNK);
            let mut chunk = Vec::new();
            reader
                .by_ref()
                .take(length)
                .read_to_end(&mut chunk)
                .map_err(Error::Read)?;
            if u64::try_from(chunk.len()).ok() != Some(length) {
                return Err(Error::Read(std::io::ErrorKind::UnexpectedEof.into()));
            }
            let end = start + length - 1;
            let request = Request::post(path)
                .header(ACCEPT, "application/json")
                .header(CONTENT_TYPE, "application/octet-stream")
                .header(CONTENT_RANGE, format!("{start}-{end}/{size}"))
                .body(chunk)
                .map_err(|error| transport::Error::Request(error.to_string()))?;
            let response = self.exchange(&request, &mut refreshed, T::send)?;
            let remaining = size - end - 1;
            Self::checked_json(Method::POST, path, response, |value| {
                value
                    .get("remainingByteCount")
                    .is_none_or(|count: &Value| *count == remaining)
            })?;
            start = end + 1;
        }
        Ok(())
    }
}
