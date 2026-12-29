// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reset of counters through tmsh.
//!
//! Nothing on the device shows that a reset ran, except a counter that is
//! lower than before. So the receipt keeps the counters from just before the
//! command.

use std::collections::BTreeMap;

use bigip_call::{Call, Class, Problem};
use bigip_conf_tree::objects::quote;
use bigip_object::{Kind, ObjectRef};
use bigip_planner::baseline::counters::{Counted, CounterReset, Observed};
use bigip_planner::baseline::step::incomplete;
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use super::device_step::{NativeStep, pending};
use crate::port::Step;
use crate::stats::{Driver, Sort, statistics, tmsh_rows};

type Counters = BTreeMap<String, u64>;

/// The kind of the rows that show the counters. A pool shows its members.
fn rows_kind(kind: Counted) -> Kind {
    Kind::new(match kind {
        Counted::Pool => "ltm/pool/members",
        Counted::Virtual | Counted::Rule => kind.kind(),
    })
}

fn command(reset: &CounterReset) -> String {
    let members = match reset.kind {
        Counted::Pool => " members",
        Counted::Virtual | Counted::Rule => "",
    };
    format!(
        "cd / ; show {} {} raw field-fmt{members}",
        reset.kind.kind().replace('/', " "),
        quote(&reset.name)
    )
}

/// Each number that only a reset makes lower, by its row and its name.
fn counters(reset: &CounterReset, text: &str) -> Result<Counters, Problem> {
    let kind = rows_kind(reset.kind);
    let of = statistics()
        .rows_of(&kind)
        .ok_or_else(|| incomplete(format!("the catalogue has no statistics of {kind}")))?;
    let (mut keys, mut names) = (vec!["@name"], Vec::new());
    for statistic in statistics().of(&kind) {
        let Some(form) = statistic.forms.get(&Driver::Tmsh) else {
            continue;
        };
        match statistic.sort {
            Sort::Counter => names.push(&*form.name),
            Sort::Key => keys.push(&*form.name),
            Sort::Gauge | Sort::Maximum | Sort::Number | Sort::Text => {}
        }
    }
    let mut all = Counters::new();
    for row in tmsh_rows(of, text)?.rows {
        let id: Vec<_> = keys.iter().filter_map(|key| row.get(*key)).collect();
        let id = id.iter().map(|key| &***key).collect::<Vec<_>>().join(" ");
        for name in &names {
            if let Some(value) = row.get(*name).and_then(|value| value.parse().ok()) {
                all.insert(format!("{id} {name}"), value);
            }
        }
    }
    Ok(all)
}

fn read<C: TmshCarrier>(
    codec: &TmshCodec<C>,
    call: &Call,
    reset: &CounterReset,
) -> Result<Counters, Problem> {
    counters(reset, &codec.software_read(call, &command(reset))?.stdout)
}

impl NativeStep for CounterReset {
    const NAME: &'static str = "counter-reset";

    fn operation(&self) -> String {
        format!("reset-{}", self.kind.kind().replace('/', "-"))
    }

    fn footprint(&self) -> String {
        format!("device.counters.{}{}", self.kind.kind(), self.name)
    }

    fn native(&self, _: &Observed) -> Result<Step, Problem> {
        Ok(Step::Tmsh {
            command: format!(
                "reset-stats {} {}",
                self.kind.kind().replace('/', " "),
                quote(&self.name)
            ),
        })
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        let reset = Self::of(key).ok_or_else(|| incomplete("unknown object with counters"))?;
        match read(codec, call, &reset) {
            Ok(counters) => Ok(Observed {
                counted: !counters.is_empty(),
            }),
            Err(problem) if problem.class == Class::NotFound => {
                codec.covers_folder_of(call, &reset.name)?;
                Ok(Observed { counted: false })
            }
            Err(problem) => Err(problem),
        }
    }

    fn witness<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
    ) -> Result<Option<String>, Problem> {
        let counters = read(codec, call, self)?;
        Ok(Some(serde_json::json!(counters).to_string()))
    }

    /// The acknowledgement is the proof. A read cannot confirm it, because
    /// traffic can raise a counter again before the read.
    fn settled<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
        _: [&Observed; 2],
        witness: Option<&str>,
        acknowledged: bool,
    ) -> Result<(), Problem> {
        if acknowledged {
            return Ok(());
        }
        let before: Counters = witness
            .and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(|| pending("the receipt has no counters from before the reset"))?;
        let now = read(codec, call, self)?;
        if before
            .iter()
            .any(|(name, old)| now.get(name).is_some_and(|value| value < old))
        {
            return Ok(());
        }
        Err(pending(
            "no counter is lower than before the reset, so the reset is not proved",
        ))
    }
}
