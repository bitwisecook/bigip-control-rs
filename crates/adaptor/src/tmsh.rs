// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the tmsh driver. tmsh text is one syntax, so this codec and
//! the archive codec read stanzas with the same text reader.

use bigip_call::{Call, Class, Problem};
use bigip_conf_tree::objects::{quote, read_objects};
use bigip_driver_tmsh::TmshDriver;
use bigip_object::{Field, Form, Kind, KindSchema, Schema};
use bigip_transport::TmshCarrier;

use crate::{Batch, DeviceIdentity, Native, ReadPlan, Source};

/// The schema of the text reader for the kinds of this slice.
#[must_use]
pub fn schema() -> Schema {
    let mut member = KindSchema::new("ltm pool members")
        .field(Field::new("address", Form::Address))
        .field(Field::new("ratio", Form::Integer))
        .field(Field::new("session", Form::Text));
    member.named_after = Some("node".into());
    let pool = KindSchema::new("ltm pool").field(Field::new(
        "members",
        Form::Parts(Kind::new("ltm pool members")),
    ));
    Schema::new([pool, member])
}

/// Reads the pools in configuration text. A read of text has no revision.
///
/// `folder` is the folder of a short name: `/Common` for a saved
/// configuration, and `/` for tmsh output after `cd /`.
#[must_use]
pub fn read_text(text: &str, folder: &str, plan: &ReadPlan, source: &str) -> Batch {
    let read = read_objects(text, folder, &schema());
    let mut batch = Batch {
        inputs: vec![],
        absent: vec![],
        source: source.into(),
        complete: read.complete,
    };
    for key in &plan.names {
        let name = key.name.as_deref();
        match read
            .inputs
            .iter()
            .find(|i| i.kind == Kind::new("ltm pool") && i.name.as_deref() == name)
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
        };
        for key in &plan.names {
            let name = key.name.as_deref().map(quote);
            match self.driver.list(call, "ltm pool", name.as_deref()) {
                Ok(text) => {
                    // The driver runs `cd /` first, so a short name is relative
                    // to the root folder.
                    let one = read_text(
                        &text,
                        "/",
                        &ReadPlan {
                            names: vec![key.clone()],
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
        Ok(batch)
    }
}
