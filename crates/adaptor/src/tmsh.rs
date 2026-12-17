// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the tmsh driver. tmsh text is one syntax, so this codec and
//! the archive codec read stanzas with the same text reader.

use bigip_call::{Call, Class, Problem};
use bigip_conf_tree::objects::{quote, read_objects};
use bigip_driver_tmsh::TmshDriver;
use bigip_transport::TmshCarrier;

use crate::{Batch, DeviceIdentity, Native, ReadPlan, Source};

/// Reads the objects of the plan in configuration text. A read of text has no revision.
///
/// `folder` is the folder of a short name: `/Common` for a saved
/// configuration, and `/` for tmsh output after `cd /`.
#[must_use]
pub fn read_text(text: &str, folder: &str, plan: &ReadPlan, source: &str) -> Batch {
    read_files(
        &[TextFile {
            text,
            folder,
            path: None,
        }],
        plan,
        source,
    )
}

/// One file of configuration text.
#[derive(Clone, Copy, Debug)]
pub struct TextFile<'a> {
    pub text: &'a str,
    /// The folder of a short name in this file, such as `/Tenant` for the
    /// file of the partition `Tenant`.
    pub folder: &'a str,
    /// The path of the file, for the span of each object.
    pub path: Option<&'a str>,
}

/// Reads the objects of the plan in several files of one configuration, in
/// the order that BIG-IP loads them.
#[must_use]
pub fn read_files(files: &[TextFile<'_>], plan: &ReadPlan, source: &str) -> Batch {
    let mut inputs = vec![];
    let mut complete = true;
    for file in files {
        let read = read_objects(file.text, file.folder, crate::schema());
        complete &= read.complete;
        let read = match file.path {
            Some(path) => read.in_file(path),
            None => read,
        };
        inputs.extend(read.inputs);
    }
    let read = bigip_conf_tree::objects::ReadObjects { inputs, complete };
    let mut batch = Batch {
        inputs: vec![],
        absent: vec![],
        source: source.into(),
        complete: read.complete,
        supplied: false,
        reach: crate::Reach::Kinds,
    };
    for input in &read.inputs {
        if crate::in_kinds(&plan.kinds, &input.kind) {
            batch.inputs.push(Native {
                input: input.clone(),
                revision: None,
            });
        }
    }
    for key in &plan.names {
        let name = key.name.as_deref();
        match read
            .inputs
            .iter()
            .find(|i| i.kind == key.kind && i.name.as_deref() == name)
        {
            Some(input) => batch.inputs.push(Native {
                input: input.clone(),
                revision: None,
            }),
            None if read.complete => batch.absent.push(key.clone()),
            None => {}
        }
    }
    batch
}

/// The tmsh codec over one carrier.
#[derive(Debug)]
pub struct TmshCodec<C> {
    driver: TmshDriver<C>,
}

impl<C: TmshCarrier> TmshCodec<C> {
    /// A codec over the carrier.
    pub fn new(carrier: C) -> Self {
        Self {
            driver: TmshDriver::new(carrier),
        }
    }
}

impl<C: TmshCarrier> Source for TmshCodec<C> {
    fn identity(&self, _call: &Call) -> Result<DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.tmsh.identity",
            "the tmsh codec does not read the identity yet",
        ))
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            source: "tmsh".into(),
            complete: true,
            // `list` gives the objects that BIG-IP supplies too.
            supplied: true,
            reach: crate::Reach::Kinds,
        };
        for key in &plan.names {
            let name = key.name.as_deref().map(quote);
            match self.driver.list(call, key.kind.as_str(), name.as_deref()) {
                Ok(text) => {
                    // The driver runs `cd /` first, so a short name is relative
                    // to the root folder.
                    let one = read_text(
                        &text,
                        "/",
                        &ReadPlan {
                            names: vec![key.clone()],
                            ..ReadPlan::default()
                        },
                        "tmsh",
                    );
                    batch.complete &= one.complete;
                    batch.inputs.extend(one.inputs);
                    batch.absent.extend(one.absent);
                }
                Err(problem) if problem.class == Class::NotFound => batch.absent.push(key.clone()),
                Err(problem) => return Err(problem.operation("adaptor.load")),
            }
        }
        for kind in &plan.kinds {
            // A family is one component of tmsh, such as `ltm monitor`.
            let component = kind.as_str().strip_suffix(" *").unwrap_or(kind.as_str());
            let text = self
                .driver
                .list(call, component, None)
                .map_err(|problem| problem.operation("adaptor.load"))?;
            let plan = ReadPlan {
                kinds: std::collections::BTreeSet::from([kind.clone()]),
                ..ReadPlan::default()
            };
            let all = read_text(&text, "/", &plan, "tmsh");
            batch.complete &= all.complete;
            batch.inputs.extend(all.inputs);
        }
        Ok(batch)
    }
}
