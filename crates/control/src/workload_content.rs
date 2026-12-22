// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_adaptor::files::Digest;
use bigip_application::native::Document;

use crate::{Class, Problem};

/// The content artefacts of native workloads, by the digest of their bytes.
#[derive(Clone, Debug, Default)]
pub struct Artefacts(BTreeMap<String, String>);

impl Artefacts {
    /// Adds one text, and gives its digest as a document names it.
    pub fn add(&mut self, text: impl Into<String>) -> String {
        let text = text.into();
        let digest = format!("sha256:{}", Digest::of(text.as_bytes()));
        self.0.insert(digest.clone(), text);
        digest
    }

    /// Gives each component of a document the content that it names.
    ///
    /// # Errors
    /// `missing-input` for content that was not added, or `invalid` for a
    /// malformed digest.
    pub fn resolve(&self, document: &Document) -> Result<Document, Problem> {
        document.with_artefacts(|digest| {
            self.0.get(digest).cloned().ok_or_else(|| {
                Problem::new(
                    Class::MissingInput,
                    "bigip.preview.path",
                    format!("the content artefact {digest} is not supplied"),
                )
            })
        })
    }
}
