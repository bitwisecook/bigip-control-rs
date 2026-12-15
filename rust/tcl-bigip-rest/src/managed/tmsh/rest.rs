// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use crate::{
    api::Api,
    appliance::{Appliance, Error},
    transport::Transport,
};

use super::{ReadError, TmshList, TmshTransport};

impl<T: Transport> TmshTransport for Api<T> {
    fn list(&self, request: &TmshList<'_>) -> Result<String, ReadError> {
        Ok(self.tmsh_list(request).map_err(Error::from)?)
    }
}

impl<T: Transport> TmshTransport for Appliance<T> {
    fn list(&self, request: &TmshList<'_>) -> Result<String, ReadError> {
        self.api().list(request)
    }
}
