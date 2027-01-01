// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Statistics: a facet of the objects of a view.
//!
//! Four drivers give statistics, each in its own form: iControl REST
//! `/stats`, tmsh `show` with `raw` and `field-fmt`, tmctl CSV and tmstat
//! segments. The tmstat part of the catalogue gives each statistic one ID,
//! such as `ltm/virtual#clientside.cur-conns`, with its sort, its unit, and
//! its name and scale in each driver. It also tells which native keys
//! identify which object.
//!
//! [`join`] reads the rows of one driver and joins each row to one object of
//! a view, for example from the pool, the address and the port to the pool
//! member. A row that agrees with no object, or with more than one, is
//! reported with its keys and is never joined by a guess. Each joined row is
//! one [`Sample`]: the object, the time and the epoch of the device, the
//! source and the values. The same device state through each driver gives
//! the same samples.

pub mod persistence;
pub mod rest;
pub mod rrd;

/// Scoped connection table reads over native tmsh.
pub mod tmsh {
    pub use crate::codec::tmsh::connections::{
        TcpConnection, TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpSample,
        TcpTuple, TmshSamples,
    };
}

use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use bigip_call::{Advice, Call, Class, Delivery, Problem};
use bigip_driver_rest::{RestDriver, rest_name};
use bigip_driver_tmctl::{Query, TmctlDriver};
use bigip_driver_tmsh::TmshDriver;
use bigip_driver_tmstat::{Rows, Rule, Segment};
use bigip_object::catalogue::{Catalogue, Part, Record};
use bigip_object::{Address, Kind, ObjectRef, Value, View};
use bigip_transport::{HttpExchange, ShellCarrier, TmshCarrier, TmshRequest};

mod native;
mod typed;

pub use native::{rest_rows, tmsh_rows};
pub use typed::{Connections, EventTiming, Leg, RuleTiming};

/// A driver that gives statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Driver {
    /// iControl REST `/stats`.
    Rest,
    /// tmsh `show`.
    Tmsh,
    /// tmctl CSV.
    Tmctl,
    /// tmstat segments.
    Tmstat,
}

impl Driver {
    /// The name, as a source and the catalogue write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Tmsh => "tmsh",
            Self::Tmctl => "tmctl",
            Self::Tmstat => "tmstat",
        }
    }
}

/// One selectable route for the statistics facet.
#[derive(Clone)]
pub enum Route {
    /// Statistics from a configuration codec over the same driver.
    Codec(Arc<dyn crate::Source>),
    /// A statistics-only route through a qualified device shell.
    Tmctl {
        /// The shell and the native table reader.
        driver: Arc<TmctlDriver<Arc<dyn ShellCarrier>>>,
        /// The role reader of the login that carries the command.
        access: Option<crate::appliance::AccessReader>,
    },
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(_) => f.write_str("codec statistics"),
            Self::Tmctl { .. } => f.write_str("tmctl statistics"),
        }
    }
}

impl Route {
    pub(crate) fn read(
        &self,
        call: &Call,
        view: &View,
        kind: &Kind,
    ) -> Result<Option<Joined>, Problem> {
        match self {
            Self::Codec(source) => source.read_statistics(call, view, kind),
            Self::Tmctl { driver, access } => {
                if !supports(Driver::Tmctl, kind) {
                    return Ok(None);
                }
                let account = access.as_ref().map(|read| read(call)).transpose()?;
                if !account.is_some_and(|access| {
                    access
                        .grants
                        .shell_statistics_driver(Driver::Tmctl.as_str())
                }) {
                    let mut problem = Problem::new(
                        Class::Denied,
                        "bigip.access.utility",
                        "tmctl requires a device-wide shell grant from its own connection",
                    )
                    .delivered(Delivery::NotSent);
                    problem.retry = Advice::Never;
                    return Err(problem);
                }
                read_tmctl(
                    call,
                    driver.as_ref(),
                    None,
                    view,
                    kind,
                    &Reading::live(Driver::Tmctl),
                )
                .map(Some)
            }
        }
    }
}

/// The ID of a statistic: the kind, `#`, and the name of the statistic, such
/// as `ltm/pool/members#serverside.cur-conns`. A statistic and a field of the
/// configuration are in different parts of the catalogue, and a sample keeps
/// only statistics.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StatId(Box<str>);

impl StatId {
    /// The statistic `name` of `kind`.
    #[must_use]
    pub fn new(kind: &str, name: &str) -> Self {
        Self(format!("{kind}#{name}").into())
    }

    /// The ID as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The kind.
    #[must_use]
    pub fn kind(&self) -> Kind {
        Kind::new(self.0.split_once('#').map_or(&*self.0, |(kind, _)| kind))
    }

    /// The name of the statistic in the kind.
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.split_once('#').map_or("", |(_, name)| name)
    }
}

impl fmt::Display for StatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a value of a statistic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sort {
    /// Only increases until a reset.
    Counter,
    /// A current value.
    Gauge,
    /// The largest value since a reset.
    Maximum,
    /// A number of which no document or test shows whether it only increases.
    Number,
    /// Text, such as a status.
    Text,
    /// A key of the row inside its object, such as the event of a timing row.
    Key,
}

impl Sort {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "counter" => Self::Counter,
            "gauge" => Self::Gauge,
            "maximum" => Self::Maximum,
            "number" => Self::Number,
            "text" => Self::Text,
            "key" => Self::Key,
            _ => return None,
        })
    }

    /// True for a number.
    #[must_use]
    pub fn is_number(self) -> bool {
        matches!(
            self,
            Self::Counter | Self::Gauge | Self::Maximum | Self::Number
        )
    }
}

/// The scale from the unit of a driver form to the unit of the statistic,
/// such as `1/8` from bits to bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    /// The multiplier.
    pub numerator: u64,
    /// The divisor.
    pub denominator: u64,
}

impl Scale {
    /// No change.
    pub const ONE: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    fn parse(text: &str) -> Option<Self> {
        let (numerator, denominator) = text.split_once('/').unwrap_or((text, "1"));
        let scale = Self {
            numerator: numerator.parse().ok()?,
            denominator: denominator.parse().ok()?,
        };
        (scale.numerator > 0 && scale.denominator > 0).then_some(scale)
    }

    /// The value in the unit of the statistic, if it is a whole number.
    #[must_use]
    pub fn apply(self, value: u64) -> Option<u64> {
        let scaled = value.checked_mul(self.numerator)?;
        scaled
            .is_multiple_of(self.denominator)
            .then(|| scaled / self.denominator)
    }
}

/// The form of a statistic in one driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// The native name: a REST or tmsh field, or a tmctl and tmstat column.
    pub name: Box<str>,
    /// The scale to the unit of the statistic.
    pub scale: Scale,
}

/// One statistic of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statistic {
    /// The ID.
    pub id: StatId,
    /// The sort.
    pub sort: Sort,
    /// The unit, such as `bytes` or `connections`.
    pub unit: Box<str>,
    /// The rule that merges the value of more than one segment.
    pub merge: Option<Rule>,
    /// The form in each driver that gives it.
    pub forms: BTreeMap<Driver, Form>,
}

/// What a native key identifies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// The full path of the object.
    Name,
    /// The full path of the object that the part is in.
    Owner,
    /// The address of the part, or of the node that it is named after.
    Address,
    /// The port of the part, from its name.
    Port,
}

impl Role {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "name" => Self::Name,
            "owner" => Self::Owner,
            "address" => Self::Address,
            "port" => Self::Port,
            _ => return None,
        })
    }
}

/// One key of a row: the native names, of which the first that the row has
/// counts, and the role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The native names, in order.
    pub names: Vec<Box<str>>,
    /// What the value identifies.
    pub role: Role,
}

/// How the rows of each driver join to the objects of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowsOf {
    /// The kind.
    pub kind: Kind,
    /// The kind of the owner, for a part such as a pool member.
    pub owner: Option<Kind>,
    /// The table of tmctl and tmstat.
    pub table: Option<Box<str>>,
    /// The keys of each driver.
    pub keys: BTreeMap<Driver, Vec<Key>>,
    /// The REST route. `{owner}` is each owner in the view, and `{name}` each
    /// object of the kind.
    pub rest_route: Option<Box<str>>,
    /// The tmsh command.
    pub tmsh_command: Option<Box<str>>,
    /// The words of a tmsh block header before the name.
    pub tmsh_header: Option<Box<str>>,
    /// The block in each tmsh block that holds one block for each part.
    pub tmsh_section: Option<Box<str>>,
}

/// The tmstat part of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    rows: BTreeMap<Kind, RowsOf>,
    statistics: BTreeMap<StatId, Statistic>,
}

impl Statistics {
    /// Reads the tmstat part of a catalogue.
    ///
    /// # Errors
    /// `invalid` with the ID of a record that does not fit.
    pub fn read(catalogue: &Catalogue) -> Result<Self, Problem> {
        let mut out = Self::default();
        for record in catalogue.records_of(Part::Tmstat, "rows") {
            let rows = rows_of(record)?;
            out.rows.insert(rows.kind.clone(), rows);
        }
        for record in catalogue.records_of(Part::Tmstat, "statistic") {
            let statistic = statistic(record)?;
            out.statistics.insert(statistic.id.clone(), statistic);
        }
        Ok(out)
    }

    /// How the rows of each driver join to the objects of a kind.
    #[must_use]
    pub fn rows_of(&self, kind: &Kind) -> Option<&RowsOf> {
        self.rows.get(kind)
    }

    /// Every kind with statistics.
    pub fn kinds(&self) -> impl Iterator<Item = &Kind> {
        self.rows.keys()
    }

    /// One statistic.
    #[must_use]
    pub fn get(&self, id: &StatId) -> Option<&Statistic> {
        self.statistics.get(id)
    }

    /// The statistics of a kind.
    pub fn of<'s>(&'s self, kind: &'s Kind) -> impl Iterator<Item = &'s Statistic> + 's {
        self.statistics
            .values()
            .filter(move |statistic| statistic.id.kind() == *kind)
    }
}

/// The tmstat part of the compiled catalogue.
///
/// # Panics
/// Never: a test reads the part of each build.
#[must_use]
pub fn statistics() -> &'static Statistics {
    static STATISTICS: OnceLock<Statistics> = OnceLock::new();
    STATISTICS.get_or_init(|| {
        Statistics::read(crate::catalogue()).expect("the tmstat part of the catalogue reads")
    })
}

fn bad(record: &Record, what: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.catalogue.tmstat",
        format!("{} {}: {what}", record.record, record.id),
    )
}

fn keys(record: &Record, text: &str) -> Result<Vec<Key>, Problem> {
    text.split(',')
        .map(|key| {
            let (names, role) = key.split_once('=').ok_or_else(|| bad(record, key))?;
            Ok(Key {
                names: names.split('|').map(Into::into).collect(),
                role: Role::named(role).ok_or_else(|| bad(record, role))?,
            })
        })
        .collect()
}

fn rows_of(record: &Record) -> Result<RowsOf, Problem> {
    let text = |name: &str| record.get(name).map(Into::into);
    let mut found = BTreeMap::new();
    for (driver, fact) in [
        (Driver::Rest, "rest.keys"),
        (Driver::Tmsh, "tmsh.keys"),
        (Driver::Tmctl, "keys"),
        (Driver::Tmstat, "keys"),
    ] {
        if let Some(keys_text) = record.get(fact) {
            found.insert(driver, keys(record, keys_text)?);
        }
    }
    Ok(RowsOf {
        kind: Kind::new(&record.id),
        owner: record.get("owner").map(Kind::new),
        table: text("table"),
        keys: found,
        rest_route: text("rest.route"),
        tmsh_command: text("tmsh.command"),
        tmsh_header: text("tmsh.header"),
        tmsh_section: text("tmsh.section"),
    })
}

fn statistic(record: &Record) -> Result<Statistic, Problem> {
    let (kind, name) = record
        .id
        .split_once('#')
        .ok_or_else(|| bad(record, "the ID has no #"))?;
    let sort = record
        .get("sort")
        .and_then(Sort::named)
        .ok_or_else(|| bad(record, "no sort"))?;
    let merge = match record.get("merge") {
        Some(rule) => Some(Rule::named(rule).ok_or_else(|| bad(record, rule))?),
        None => None,
    };
    let mut forms = BTreeMap::new();
    for (driver, fact) in [
        (Driver::Rest, "rest"),
        (Driver::Tmsh, "tmsh"),
        (Driver::Tmctl, "column"),
        (Driver::Tmstat, "column"),
    ] {
        let Some(native) = record.get(fact) else {
            continue;
        };
        let scale = match record.get(&format!("{fact}.scale")) {
            Some(scale) => Scale::parse(scale).ok_or_else(|| bad(record, scale))?,
            None => Scale::ONE,
        };
        forms.insert(
            driver,
            Form {
                name: native.into(),
                scale,
            },
        );
    }
    Ok(Statistic {
        id: StatId::new(kind, name),
        sort,
        unit: record.get("unit").unwrap_or_default().into(),
        merge,
        forms,
    })
}

/// The name of a source of samples, such as `tmctl` or the name of a segment.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceId(pub Box<str>);

/// The epoch of the counters. It changes when the counters restart, such as
/// at a restart of TMM. Two samples of a counter give a rate only in the same
/// epoch.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(pub Box<str>);

/// The values of the statistics of one object, at one time of the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    /// The authority of the configuration view that supplied the object's identity.
    pub authority: Box<str>,
    /// The object.
    pub object: ObjectRef,
    /// The time the device reported, when available.
    pub time: Option<SystemTime>,
    /// The counter epoch, when established by the source.
    pub epoch: Option<Epoch>,
    /// The source.
    pub source: SourceId,
    /// The values, by statistic. A number is an integer in the unit of the
    /// statistic.
    pub values: BTreeMap<StatId, Value>,
}

impl Sample {
    /// The reported time as signed nanoseconds from the Unix epoch.
    #[must_use]
    pub fn time_unix_ns(&self) -> Option<i128> {
        let time = self.time?;
        let nanos = |duration: std::time::Duration| {
            i128::from(duration.as_secs()) * 1_000_000_000 + i128::from(duration.subsec_nanos())
        };
        Some(match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(duration) => nanos(duration),
            Err(before) => -nanos(before.duration()),
        })
    }

    /// The number of a statistic.
    #[must_use]
    pub fn number(&self, statistic: &StatId) -> Option<u64> {
        match self.values.get(statistic)? {
            Value::Integer(number) => u64::try_from(*number).ok(),
            _ => None,
        }
    }

    /// The increase of a counter since an earlier sample of the same object.
    /// A lower value or another epoch is a reset, and gives nothing.
    #[must_use]
    pub fn increase(&self, before: &Self, counter: &StatId) -> Option<u64> {
        let sort = statistics().get(counter)?.sort;
        if sort != Sort::Counter
            || self.authority != before.authority
            || self.object != before.object
            || self.epoch.is_none()
            || self.epoch != before.epoch
        {
            return None;
        }
        self.number(counter)?.checked_sub(before.number(counter)?)
    }
}

/// When and from where one read of statistics came. The codec of the driver
/// that read the rows gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The source.
    pub source: SourceId,
    /// The time the device reported, when available.
    pub time: Option<SystemTime>,
    /// The counter epoch, when established by the source.
    pub epoch: Option<Epoch>,
}

impl Reading {
    /// Source information for a live route that has no qualified clock or epoch.
    pub(crate) fn live(driver: Driver) -> Self {
        Self {
            source: SourceId(driver.as_str().into()),
            time: None,
            epoch: None,
        }
    }
}

/// One row of a driver, as native names and text values.
pub type NativeRow = BTreeMap<Box<str>, Box<str>>;

/// The rows of one driver, before the join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRows {
    /// The driver.
    pub driver: Driver,
    /// The rows.
    pub rows: Vec<NativeRow>,
    /// The merge rule of each column, where the driver gives it.
    pub rules: BTreeMap<Box<str>, Rule>,
}

impl NativeRows {
    /// The rows of the tmctl driver. CSV gives no merge rule.
    #[must_use]
    pub fn from_tmctl(rows: &bigip_driver_tmctl::Rows) -> Self {
        Self {
            driver: Driver::Tmctl,
            rows: rows
                .rows
                .iter()
                .map(|row| {
                    rows.columns
                        .iter()
                        .map(|name| name.as_str().into())
                        .zip(row.iter().map(|value| value.as_str().into()))
                        .collect()
                })
                .collect(),
            rules: BTreeMap::new(),
        }
    }

    /// The rows of the tmstat driver, with the merge rule of each column.
    #[must_use]
    pub fn from_rows(driver: Driver, rows: &Rows) -> Self {
        let names: Vec<Box<str>> = rows
            .columns
            .iter()
            .map(|c| c.name.as_str().into())
            .collect();
        Self {
            driver,
            rows: rows
                .rows
                .iter()
                .map(|row| {
                    names
                        .iter()
                        .cloned()
                        .zip(row.iter().map(|value| value.as_str().into()))
                        .collect()
                })
                .collect(),
            rules: rows
                .columns
                .iter()
                .filter_map(|c| Some((c.name.as_str().into(), c.rule?)))
                .collect(),
        }
    }
}

/// A row that agrees with no object, or with more than one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unjoined {
    /// The kind of the rows.
    pub kind: Kind,
    /// The keys of the row, by native name.
    pub keys: NativeRow,
    /// The objects that agree. Empty when none does.
    pub matches: Vec<ObjectRef>,
}

/// A value that does not fit its statistic, such as text for a counter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The object.
    pub object: ObjectRef,
    /// The statistic.
    pub statistic: StatId,
    /// The native text.
    pub text: Box<str>,
}

/// The rows of one driver joined to the objects of a view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joined {
    /// One sample for each row that agrees with one object.
    pub samples: Vec<Sample>,
    /// The rows that agree with no object, or with more than one.
    pub unjoined: Vec<Unjoined>,
    /// The values that do not fit their statistic.
    pub refused: Vec<Refused>,
}

/// A statistics read associated with the view used to resolve its object keys.
#[derive(Clone, Debug)]
pub struct Facet {
    view: View,
    samples: BTreeMap<ObjectRef, Vec<Sample>>,
    unjoined: Vec<Unjoined>,
    refused: Vec<Refused>,
}

impl Facet {
    pub(crate) fn new(view: &View, joined: Joined) -> Self {
        let mut samples: BTreeMap<ObjectRef, Vec<Sample>> = BTreeMap::new();
        for sample in joined.samples {
            samples
                .entry(sample.object.clone())
                .or_default()
                .push(sample);
        }
        Self {
            view: view.clone(),
            samples,
            unjoined: joined.unjoined,
            refused: joined.refused,
        }
    }

    /// Reads the tmctl table for `kind` and joins it to the supplied view.
    ///
    /// # Errors
    /// The driver refused the read or the catalogue does not describe its rows.
    pub fn from_tmctl<C: ShellCarrier>(
        call: &Call,
        driver: &TmctlDriver<C>,
        directory: Option<&str>,
        view: &View,
        kind: &Kind,
        reading: &Reading,
    ) -> Result<Self, Problem> {
        read_tmctl(call, driver, directory, view, kind, reading).map(|rows| Self::new(view, rows))
    }

    /// Joins the merged table of saved tmstat segments to the supplied view.
    ///
    /// # Errors
    /// A segment was invalid or its merge rules disagreed with the catalogue.
    pub fn from_tmstat(
        segments: &[Segment],
        view: &View,
        kind: &Kind,
        reading: &Reading,
    ) -> Result<Self, Problem> {
        read_tmstat(segments, view, kind, reading).map(|rows| Self::new(view, rows))
    }

    /// The configuration view used to resolve the rows.
    #[must_use]
    pub const fn view(&self) -> &View {
        &self.view
    }

    /// The samples attributed to this object, including separate rows such as iRule events.
    #[must_use]
    pub fn samples(&self, object: &ObjectRef) -> &[Sample] {
        self.samples.get(object).map_or(&[], Vec::as_slice)
    }

    /// Every joined sample in object-key order, preserving rows of each object.
    pub fn all_samples(&self) -> impl Iterator<Item = &Sample> {
        self.samples.values().flatten()
    }

    /// Rows with missing or ambiguous object identity.
    #[must_use]
    pub fn unjoined(&self) -> &[Unjoined] {
        &self.unjoined
    }

    /// Fields rejected by the catalogue's encoding and conversion rules.
    #[must_use]
    pub fn refused(&self) -> &[Refused] {
        &self.refused
    }
}

pub(crate) fn unsupported(message: String) -> Problem {
    let mut problem = Problem::new(Class::Unsupported, "bigip.stats.unsupported", message);
    problem.retry = Advice::Never;
    problem
}

/// Joins the rows of one driver to the objects of a kind in a view.
///
/// # Errors
/// `unsupported` when the catalogue has no rows of the driver for the kind;
/// `integrity` when a segment gives a merge rule that is not the rule of the
/// catalogue, because the two forms are then not one statistic.
pub fn join(
    view: &View,
    kind: &Kind,
    rows: &NativeRows,
    reading: &Reading,
) -> Result<Joined, Problem> {
    let catalogue = statistics();
    let of = catalogue
        .rows_of(kind)
        .ok_or_else(|| unsupported(format!("the catalogue has no statistics of {kind}")))?;
    let keys = of.keys.get(&rows.driver).ok_or_else(|| {
        unsupported(format!(
            "the catalogue has no {} rows of {kind}",
            rows.driver.as_str()
        ))
    })?;
    let forms: Vec<(&Statistic, &Form)> = catalogue
        .of(kind)
        .filter_map(|s| Some((s, s.forms.get(&rows.driver)?)))
        .collect();
    for (statistic, form) in &forms {
        if let (Some(given), Some(rule)) = (rows.rules.get(&form.name), statistic.merge)
            && *given != rule
        {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.stats.merge",
                format!(
                    "the column {} merges by {}, and the catalogue gives {} for {}",
                    form.name,
                    given.as_str(),
                    rule.as_str(),
                    statistic.id
                ),
            ));
        }
    }
    let mut joined = Joined::default();
    for row in &rows.rows {
        let mut found = BTreeMap::new();
        let mut native = NativeRow::new();
        for key in keys {
            if let Some((name, value)) = key
                .names
                .iter()
                .find_map(|name| Some((name, row.get(name)?)))
            {
                found.insert(key.role, &**value);
                native.insert(name.clone(), value.clone());
            }
        }
        let matches = if found.len() == keys.len() {
            objects(view, of, &found)
        } else {
            vec![]
        };
        let [object] = matches.as_slice() else {
            joined.unjoined.push(Unjoined {
                kind: kind.clone(),
                keys: native,
                matches,
            });
            continue;
        };
        let mut values = BTreeMap::new();
        for (statistic, form) in &forms {
            let Some(text) = row.get(&form.name) else {
                continue;
            };
            match value(statistic, form, text) {
                Some(value) => {
                    values.insert(statistic.id.clone(), value);
                }
                None => joined.refused.push(Refused {
                    object: object.clone(),
                    statistic: statistic.id.clone(),
                    text: text.clone(),
                }),
            }
        }
        joined.samples.push(Sample {
            authority: view.authority().into(),
            object: object.clone(),
            time: reading.time,
            epoch: reading.epoch.clone(),
            source: reading.source.clone(),
            values,
        });
    }
    Ok(joined)
}

/// The value of a statistic from its native text, in the unit of the
/// statistic. A number that does not fit a signed 64-bit value is refused.
fn value(statistic: &Statistic, form: &Form, text: &str) -> Option<Value> {
    if !statistic.sort.is_number() {
        return Some(Value::Text(text.into()));
    }
    let number = form.scale.apply(text.trim().parse().ok()?)?;
    Some(Value::Integer(i64::try_from(number).ok()?))
}

/// The full path of a name that tmsh writes relative to `/`.
fn full(name: &str) -> String {
    if name.starts_with('/') {
        name.into()
    } else {
        format!("/{name}")
    }
}

/// The objects of a view that the keys of a row identify.
fn objects(view: &View, of: &RowsOf, keys: &BTreeMap<Role, &str>) -> Vec<ObjectRef> {
    let Some(owner) = keys.get(&Role::Owner) else {
        let Some(name) = keys.get(&Role::Name) else {
            return vec![];
        };
        // An interface has a name without a folder, such as `1.1`.
        let found = [full(name).as_str(), name]
            .into_iter()
            .find_map(|name| view.get(&ObjectRef::new(of.kind.clone(), name)));
        return found.map(|o| o.reference().clone()).into_iter().collect();
    };
    let Some(owner_kind) = &of.owner else {
        return vec![];
    };
    let Some(owner) = view.get(&ObjectRef::new(owner_kind.clone(), &full(owner))) else {
        return vec![];
    };
    let address = match keys.get(&Role::Address) {
        Some(text) => match row_address(text) {
            Some(address) => Some(address),
            None => return vec![],
        },
        None => None,
    };
    let port = match keys.get(&Role::Port) {
        Some(text) => match text.trim().parse::<u16>() {
            Ok(port) => Some(port),
            Err(_) => return vec![],
        },
        None => None,
    };
    owner
        .parts()
        .filter(|part| *part.kind() == of.kind)
        .filter(|part| {
            keys.get(&Role::Name)
                .is_none_or(|name| part.name() == Some(full(name).as_str()))
        })
        .filter(|part| port.is_none_or(|port| part_port(part.name()) == Some(port)))
        .filter(|part| {
            address.is_none_or(|(ip, domain)| {
                part_address(*part).is_some_and(|own| {
                    canonical(own.ip) == ip
                        && domain.is_none_or(|domain| own.route_domain.unwrap_or(0) == domain)
                })
            })
        })
        .map(|part| part.reference().clone())
        .collect()
}

/// The address of a part, or of the node that it is named after.
fn part_address(part: bigip_object::Object<'_>) -> Option<Address> {
    let address = |value: Option<&Value>| match value {
        Some(Value::Address(address)) => Some(*address),
        Some(Value::Text(text)) => text.parse().ok(),
        _ => None,
    };
    address(part.value("address")).or_else(|| {
        address(
            part.link("node")
                .ok()
                .and_then(|node| node.value("address")),
        )
    })
}

/// The port in the name of a part, such as `443` in `/P/web1:https`.
fn part_port(name: Option<&str>) -> Option<u16> {
    let (_, port) = bigip_object::name::split_port(name?)?;
    port.parse().ok().or_else(|| {
        let number = bigip_conf_tree::model::port_names::name_to_port(port)?;
        u16::try_from(number).ok()
    })
}

/// An address of a row: text such as `10.0.0.1%2`, or the bytes of an IPv6
/// address as hex numbers with colons, as tmctl prints an address column.
/// Bytes after the first 16 are not a part of the address.
fn row_address(text: &str) -> Option<(IpAddr, Option<u32>)> {
    let bytes: Option<Vec<u8>> = text
        .split(':')
        .map(|byte| {
            (byte.len() == 2)
                .then(|| u8::from_str_radix(byte, 16).ok())
                .flatten()
        })
        .collect();
    if let Some(bytes) = bytes.filter(|bytes| bytes.len() >= 16) {
        let octets: [u8; 16] = bytes[..16].try_into().ok()?;
        return Some((canonical(IpAddr::from(octets)), None));
    }
    let address: Address = text.trim().parse().ok()?;
    Some((canonical(address.ip), address.route_domain))
}

/// An IPv4 address in IPv6 form is the IPv4 address.
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

fn rows_or_unsupported(kind: &Kind) -> Result<&'static RowsOf, Problem> {
    statistics()
        .rows_of(kind)
        .ok_or_else(|| unsupported(format!("the catalogue has no statistics of {kind}")))
}

pub(crate) fn supports(driver: Driver, kind: &Kind) -> bool {
    statistics().rows_of(kind).is_some_and(|rows| {
        rows.keys.contains_key(&driver)
            && match driver {
                Driver::Rest => rows.rest_route.is_some(),
                Driver::Tmsh => rows.tmsh_command.is_some(),
                Driver::Tmctl | Driver::Tmstat => rows.table.is_some(),
            }
    })
}

/// Reads the statistics of a kind through iControl REST, for the objects of
/// a view.
///
/// # Errors
/// The problem of the driver; as [`join`].
pub fn read_rest<E: HttpExchange>(
    call: &Call,
    driver: &RestDriver<E>,
    view: &View,
    kind: &Kind,
    reading: &Reading,
) -> Result<Joined, Problem> {
    let of = rows_or_unsupported(kind)?;
    let route = of
        .rest_route
        .as_deref()
        .ok_or_else(|| unsupported(format!("the catalogue has no REST route of {kind}")))?;
    let names = |kind: &Kind| -> Vec<String> {
        view.objects()
            .filter(|object| object.kind() == kind && object.parent().is_none())
            .filter_map(|object| object.name().map(rest_name))
            .collect()
    };
    let paths: Vec<String> = if route.contains("{owner}") {
        let owner = of.owner.as_ref().map_or_default(names);
        owner
            .iter()
            .map(|name| route.replace("{owner}", name))
            .collect()
    } else if route.contains("{name}") {
        names(kind)
            .iter()
            .map(|name| route.replace("{name}", name))
            .collect()
    } else {
        vec![route.into()]
    };
    let mut rows = NativeRows {
        driver: Driver::Rest,
        rows: vec![],
        rules: BTreeMap::new(),
    };
    for path in paths {
        rows.rows.extend(rest_rows(&driver.get(call, &path)?).rows);
    }
    join(view, kind, &rows, reading)
}

/// Reads the statistics of a kind through tmsh `show`, for the objects of a
/// view.
///
/// # Errors
/// The problem of the driver; `invalid` for output that is not `field-fmt`;
/// as [`join`].
pub fn read_tmsh<C: TmshCarrier>(
    call: &Call,
    driver: &TmshDriver<C>,
    view: &View,
    kind: &Kind,
    reading: &Reading,
) -> Result<Joined, Problem> {
    let of = rows_or_unsupported(kind)?;
    let command = of
        .tmsh_command
        .as_deref()
        .ok_or_else(|| unsupported(format!("the catalogue has no tmsh command of {kind}")))?;
    let request = TmshRequest {
        command: Some(format!("cd / ; {command}")),
        input: None,
        secret: false,
    };
    let reply = driver.run(call, &request, crate::steps::STATS_READ.class)?;
    join(view, kind, &tmsh_rows(of, &reply.stdout)?, reading)
}

/// Reads the statistics of a kind through tmctl, for the objects of a view.
/// `directory` is the directory of segments, such as the one with a segment
/// for each TMM.
///
/// # Errors
/// The problem of the driver; as [`join`].
pub fn read_tmctl<C: ShellCarrier>(
    call: &Call,
    driver: &TmctlDriver<C>,
    directory: Option<&str>,
    view: &View,
    kind: &Kind,
    reading: &Reading,
) -> Result<Joined, Problem> {
    let table = table_of(kind)?;
    let mut query = Query::table(table);
    query.directory = directory.map(Into::into);
    let rows = driver.table(call, &query)?;
    join(view, kind, &NativeRows::from_tmctl(&rows), reading)
        .map_err(|problem| problem.delivered(Delivery::Answered))
}

/// Joins the statistics of a kind in segments that the tmstat driver read,
/// merged in their order, to the objects of a view.
///
/// # Errors
/// As [`bigip_driver_tmstat::merge`] and [`join`].
pub fn read_tmstat(
    segments: &[Segment],
    view: &View,
    kind: &Kind,
    reading: &Reading,
) -> Result<Joined, Problem> {
    let table = table_of(kind)?;
    let rows =
        bigip_driver_tmstat::merge(segments, table, bigip_driver_tmstat::Options::default())?
            .unwrap_or_else(|| Rows {
                table: table.into(),
                ..Rows::default()
            });
    join(
        view,
        kind,
        &NativeRows::from_rows(Driver::Tmstat, &rows),
        reading,
    )
}

fn table_of(kind: &Kind) -> Result<&'static str, Problem> {
    rows_or_unsupported(kind)?
        .table
        .as_deref()
        .ok_or_else(|| unsupported(format!("the catalogue has no tmctl table of {kind}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tmstat_part_of_the_catalogue_reads() {
        let statistics = Statistics::read(crate::catalogue()).unwrap();
        let schema = crate::schema();
        for kind in statistics.kinds() {
            assert!(schema.get(kind).is_some(), "{kind} is a kind of the model");
            assert!(
                statistics.of(kind).next().is_some(),
                "{kind} has statistics"
            );
        }
        let member = Kind::new(crate::MEMBER);
        let rows = statistics.rows_of(&member).unwrap();
        assert_eq!(rows.owner, Some(Kind::new(crate::POOL)));
        let bytes = statistics
            .get(&StatId::new(crate::MEMBER, "serverside.bytes-in"))
            .unwrap();
        assert_eq!(bytes.sort, Sort::Counter);
        assert_eq!(bytes.merge, Some(Rule::Sum));
        assert_eq!(bytes.forms[&Driver::Rest].scale.apply(80), Some(10));
        assert_eq!(bytes.forms[&Driver::Rest].scale.apply(81), None);
    }

    #[test]
    fn an_address_column_is_an_ipv6_address_and_bytes_after_it() {
        let mapped = "00:00:00:00:00:00:00:00:00:00:FF:FF:0A:00:00:01:01:02:03:04";
        assert_eq!(
            row_address(mapped),
            Some(("10.0.0.1".parse().unwrap(), None))
        );
        assert_eq!(
            row_address("10.0.0.2%2"),
            Some(("10.0.0.2".parse().unwrap(), Some(2)))
        );
        assert_eq!(row_address("not an address"), None);
        assert_eq!(part_port(Some("/P/web1:https")), Some(443));
        assert_eq!(part_port(Some("/P/2001:db8::1.80")), Some(80));
    }
}
