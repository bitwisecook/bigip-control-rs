// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The equivalence cases for statistics: one state of the counters of the
//! pool members, as iControl REST, tmsh, tmctl and tmstat give it, joins to
//! the same objects with the same values.

mod support;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bigip_adaptor::stats::{
    self, Driver, Epoch, Facet, Joined, NativeRows, Reading, Sample, SourceId, StatId, statistics,
};
use bigip_adaptor::{Bound, Read, View, codec::archive::ArchiveCodec, load};
use bigip_call::Call;
use bigip_driver_tmstat::writer::{Put, SegmentSpec, TableSpec};
use bigip_driver_tmstat::{ColumnType, Rule, Segment};
use bigip_object::{Coverage, Input, Kind, ObjectRef, Schema, Value};
use bigip_transport::{ShellCarrier, ShellReply, ShellRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};
use support::SAVED;

const MEMBERS: &str = "ltm/pool/members";

/// One member: its pool, address, port and the seven counters, in the units
/// of the catalogue (bytes, packets, connections).
struct Member {
    name: &'static str,
    address: [u8; 4],
    port: u16,
    bytes_in: u64,
    bytes_out: u64,
    pkts_in: u64,
    pkts_out: u64,
    cur_conns: u64,
    max_conns: u64,
    tot_conns: u64,
}

const STATE: [Member; 2] = [
    Member {
        name: "/P/web1:https",
        address: [10, 0, 0, 1],
        port: 443,
        bytes_in: 1_000,
        bytes_out: 64_000,
        pkts_in: 20,
        pkts_out: 50,
        cur_conns: 3,
        max_conns: 9,
        tot_conns: 41,
    },
    Member {
        name: "/P/web2:8443",
        address: [10, 0, 0, 2],
        port: 8443,
        bytes_in: 7,
        bytes_out: 0,
        pkts_in: 1,
        pkts_out: 0,
        cur_conns: 0,
        max_conns: 1,
        tot_conns: 1,
    },
];

fn view() -> View {
    let bytes = Arc::new(Bytes::new("bigip.conf", SAVED.as_bytes().to_vec()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let keys = vec![
        ObjectRef::new("ltm/pool", "/P/web"),
        ObjectRef::new("ltm/node", "/P/web1"),
        ObjectRef::new("ltm/node", "/P/web2"),
    ];
    load(&Call::new(), "east-a", &codec, &Read::keys(keys)).unwrap()
}

fn reading(driver: Driver) -> Reading {
    Reading {
        source: SourceId(driver.as_str().into()),
        time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        epoch: Some(Epoch("boot-1".into())),
    }
}

fn dotted(address: [u8; 4]) -> String {
    address.map(|octet| octet.to_string()).join(".")
}

/// The address column of tmctl and tmstat: IPv6, IPv4 mapped, then four bytes.
fn address_bytes(address: [u8; 4]) -> [u8; 20] {
    let mut bytes = [0; 20];
    bytes[10] = 0xff;
    bytes[11] = 0xff;
    bytes[12..16].copy_from_slice(&address);
    bytes
}

fn address_hex(address: [u8; 4]) -> String {
    address_bytes(address)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn rest_reply() -> Json {
    let mut entries = serde_json::Map::new();
    for m in &STATE {
        let nested = json!({"entries": {
            "poolName": {"description": "/P/web"},
            "addr": {"description": dotted(m.address)},
            "port": {"value": m.port},
            "serverside.bitsIn": {"value": m.bytes_in * 8},
            "serverside.bitsOut": {"value": m.bytes_out * 8},
            "serverside.pktsIn": {"value": m.pkts_in},
            "serverside.pktsOut": {"value": m.pkts_out},
            "serverside.curConns": {"value": m.cur_conns},
            "serverside.maxConns": {"value": m.max_conns},
            "serverside.totConns": {"value": m.tot_conns},
            "status.availabilityState": {"description": "available"},
        }});
        entries.insert(
            format!(
                "https://localhost/mgmt/tm/ltm/pool/~P~web/members/{}/stats",
                m.port
            ),
            json!({"nestedStats": nested}),
        );
    }
    json!({"kind": "tm:ltm:pool:members:memberscollectionstats", "entries": entries})
}

fn tmsh_text() -> String {
    let mut text = String::from("ltm pool /P/web {\n    members {\n");
    for m in &STATE {
        let _ = write!(
            text,
            "        {name} {{\n            addr {addr}\n            pool-name /P/web\n            \
             port {port}\n            serverside.bits-in {bi}\n            serverside.bits-out \
             {bo}\n            serverside.pkts-in {pi}\n            serverside.pkts-out {po}\n            \
             serverside.cur-conns {cc}\n            serverside.max-conns {mc}\n            \
             serverside.tot-conns {tc}\n            status.availability-state available\n        }}\n",
            name = m.name,
            addr = dotted(m.address),
            port = m.port,
            bi = m.bytes_in * 8,
            bo = m.bytes_out * 8,
            pi = m.pkts_in,
            po = m.pkts_out,
            cc = m.cur_conns,
            mc = m.max_conns,
            tc = m.tot_conns,
        );
    }
    text.push_str("    }\n}\n");
    text
}

const COLUMNS: [&str; 10] = [
    "pool_name",
    "addr",
    "port",
    "serverside.bytes_in",
    "serverside.bytes_out",
    "serverside.pkts_in",
    "serverside.pkts_out",
    "serverside.cur_conns",
    "serverside.max_conns",
    "serverside.tot_conns",
];

fn tmctl_csv() -> String {
    let mut text = COLUMNS.join(",");
    text.push('\n');
    for m in &STATE {
        let values = [
            "/P/web".to_owned(),
            address_hex(m.address),
            m.port.to_string(),
            m.bytes_in.to_string(),
            m.bytes_out.to_string(),
            m.pkts_in.to_string(),
            m.pkts_out.to_string(),
            m.cur_conns.to_string(),
            m.max_conns.to_string(),
            m.tot_conns.to_string(),
        ];
        text.push_str(&values.join(","));
        text.push('\n');
    }
    text
}

/// One segment for each TMM. The two halves of each counter sum to the state.
fn segments() -> Vec<Segment> {
    let table = || {
        TableSpec::new("pool_member_stat")
            .column("pool_name", 64, ColumnType::Text, Rule::Key)
            .column("addr", 20, ColumnType::Hex, Rule::Key)
            .column("port", 2, ColumnType::Unsigned, Rule::Key)
            .column("serverside.bytes_in", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.bytes_out", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.pkts_in", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.pkts_out", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.cur_conns", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.max_conns", 8, ColumnType::Unsigned, Rule::Sum)
            .column("serverside.tot_conns", 8, ColumnType::Unsigned, Rule::Sum)
    };
    let half = |value: u64, first: bool| if first { value / 2 } else { value - value / 2 };
    (0..2)
        .map(|tmm| {
            let first = tmm == 0;
            let mut spec = table();
            let addresses: Vec<[u8; 20]> = STATE.iter().map(|m| address_bytes(m.address)).collect();
            for (m, address) in STATE.iter().zip(&addresses) {
                spec = spec.row(&[
                    Put::Text("/P/web"),
                    Put::Bytes(address),
                    Put::Unsigned(u64::from(m.port)),
                    Put::Unsigned(half(m.bytes_in, first)),
                    Put::Unsigned(half(m.bytes_out, first)),
                    Put::Unsigned(half(m.pkts_in, first)),
                    Put::Unsigned(half(m.pkts_out, first)),
                    Put::Unsigned(half(m.cur_conns, first)),
                    Put::Unsigned(half(m.max_conns, first)),
                    Put::Unsigned(half(m.tot_conns, first)),
                ]);
            }
            let bytes = SegmentSpec::new(tmm + 1)
                .generation(47 + tmm, false)
                .label(bigip_driver_tmstat::Label {
                    tree: "+-".into(),
                    name: format!("tmm{tmm}"),
                    created: "Tue Nov 14 22:13:20 2023".into(),
                    time: 1_700_000_000 + i64::from(tmm),
                })
                .table(spec)
                .encode();
            Segment::parse(&format!("tmm{tmm}"), bytes).unwrap()
        })
        .collect()
}

fn joined(driver: Driver) -> Joined {
    let view = view();
    let kind = bigip_object::Kind::new(MEMBERS);
    let of = statistics().rows_of(&kind).unwrap();
    let reading = reading(driver);
    match driver {
        Driver::Rest => stats::join(&view, &kind, &stats::rest_rows(&rest_reply()), &reading),
        Driver::Tmsh => stats::join(
            &view,
            &kind,
            &stats::tmsh_rows(of, &tmsh_text()).unwrap(),
            &reading,
        ),
        Driver::Tmctl => {
            let rows = bigip_driver_tmctl::parse_table("pool_member_stat", &tmctl_csv()).unwrap();
            stats::join(&view, &kind, &NativeRows::from_tmctl(&rows), &reading)
        }
        Driver::Tmstat => stats::read_tmstat(&segments(), &view, &kind, &reading),
    }
    .unwrap()
}

/// The objects and values of samples, without their source and the status.
fn facts(samples: &[Sample]) -> BTreeMap<ObjectRef, BTreeMap<StatId, Value>> {
    samples
        .iter()
        .map(|sample| (sample.object.clone(), numbers(sample)))
        .collect()
}

struct TmctlFixture;

impl ShellCarrier for TmctlFixture {
    fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, bigip_call::Problem> {
        assert!(request.command.contains("pool_member_stat"));
        Ok(ShellReply {
            stdout: tmctl_csv().into_bytes(),
            stderr: vec![],
            exit: Some(0),
        })
    }
}

/// The values without the status, which only REST and tmsh give.
fn numbers(sample: &Sample) -> BTreeMap<StatId, Value> {
    let mut values = sample.values.clone();
    values.retain(|id, _| !id.name().starts_with("status."));
    values
}

#[test]
fn tmctl_and_saved_tmstat_attach_the_same_samples_to_the_view() {
    let view = view();
    let kind = bigip_object::Kind::new(MEMBERS);
    let tmctl = Facet::from_tmctl(
        &Call::new(),
        &bigip_driver_tmctl::TmctlDriver::new(TmctlFixture),
        None,
        &view,
        &kind,
        &reading(Driver::Tmctl),
    )
    .unwrap();
    let tmstat = Facet::from_tmstat(&segments(), &view, &kind, &reading(Driver::Tmstat)).unwrap();
    for sample in joined(Driver::Rest).samples {
        for facet in [&tmctl, &tmstat] {
            assert_eq!(facet.view().authority(), view.authority());
            assert_eq!(facet.unjoined(), []);
            assert_eq!(facet.samples(&sample.object)[0].values, numbers(&sample));
        }
    }
}

#[test]
fn segment_creation_and_structure_do_not_supply_sample_time_or_counter_epoch() {
    let segments = segments();
    assert_eq!(segments[0].generation(), 47);
    assert_eq!(segments[0].labels().unwrap()[0].time, 1_700_000_000);
    let joined = stats::read_tmstat(
        &segments,
        &view(),
        &bigip_object::Kind::new(MEMBERS),
        &Reading {
            time: None,
            epoch: None,
            ..reading(Driver::Tmstat)
        },
    )
    .unwrap();
    assert_eq!(joined.samples.len(), STATE.len());
    for sample in joined.samples {
        assert_eq!(sample.time, None);
        assert_eq!(sample.epoch, None);
    }
}

#[test]
fn rest_tmsh_tmctl_and_tmstat_give_the_same_samples_of_the_members() {
    let drivers = [Driver::Rest, Driver::Tmsh, Driver::Tmctl, Driver::Tmstat];
    let all: Vec<Joined> = drivers.iter().map(|d| joined(*d)).collect();
    for (driver, joined) in drivers.iter().zip(&all) {
        assert!(
            joined.unjoined.is_empty(),
            "{driver:?}: {:?}",
            joined.unjoined
        );
        assert!(
            joined.refused.is_empty(),
            "{driver:?}: {:?}",
            joined.refused
        );
        assert_eq!(joined.samples.len(), 2, "{driver:?}");
    }
    let expected = facts(&all[0].samples);
    for (driver, joined) in drivers.iter().zip(&all).skip(1) {
        assert_eq!(facts(&joined.samples), expected, "{driver:?}");
    }
    let availability = StatId::new(MEMBERS, "status.availability");
    for sample in all[..2].iter().flat_map(|joined| &joined.samples) {
        assert_eq!(
            sample.values.get(&availability),
            Some(&Value::Text("available".into()))
        );
    }
    // The values are the state, in the units of the catalogue.
    let web1 = all[0]
        .samples
        .iter()
        // The view gives the port of a member as a number.
        .find(|s| s.object.to_string().ends_with("/P/web1:443"))
        .unwrap();
    let bytes_in = StatId::new(MEMBERS, "serverside.bytes-in");
    let tot_conns = StatId::new(MEMBERS, "serverside.tot-conns");
    assert_eq!(web1.number(&bytes_in), Some(1_000));
    assert_eq!(web1.number(&tot_conns), Some(41));
    for (driver, joined) in drivers.iter().zip(&all) {
        assert!(
            joined
                .samples
                .iter()
                .all(|s| s.source.0.as_ref() == driver.as_str()),
            "{driver:?}"
        );
    }
}

#[test]
fn a_row_of_no_member_is_reported_with_its_keys_and_not_joined() {
    let view = view();
    let kind = bigip_object::Kind::new(MEMBERS);
    let mut csv = tmctl_csv();
    let _ = writeln!(
        csv,
        "/P/web,{},80,1,1,1,1,0,1,1",
        address_hex([10, 0, 0, 9])
    );
    let rows = bigip_driver_tmctl::parse_table("pool_member_stat", &csv).unwrap();
    let joined = stats::join(
        &view,
        &kind,
        &NativeRows::from_tmctl(&rows),
        &reading(Driver::Tmctl),
    )
    .unwrap();
    assert_eq!(joined.samples.len(), 2);
    assert_eq!(joined.unjoined.len(), 1);
    assert_eq!(joined.unjoined[0].matches, []);
    assert_eq!(
        joined.unjoined[0].keys.get("port").map(AsRef::as_ref),
        Some("80")
    );
}

#[test]
fn a_counter_increases_only_within_one_epoch() {
    let before = joined(Driver::Tmctl).samples;
    let mut later = before.clone();
    let tot_conns = StatId::new(MEMBERS, "serverside.tot-conns");
    for sample in &mut later {
        if let Some(Value::Integer(n)) = sample.values.get_mut(&tot_conns) {
            *n += 5;
        }
    }
    assert_eq!(later[0].increase(&before[0], &tot_conns), Some(5));
    let mut restarted = later[0].clone();
    restarted.epoch = Some(Epoch("boot-2".into()));
    assert_eq!(restarted.increase(&before[0], &tot_conns), None);
    let mut unqualified_before = before[0].clone();
    unqualified_before.epoch = None;
    let mut unqualified_after = later[0].clone();
    unqualified_after.epoch = None;
    assert_eq!(
        unqualified_after.increase(&unqualified_before, &tot_conns),
        None
    );
    let mut another_authority = later[0].clone();
    another_authority.authority = "west".into();
    assert_eq!(another_authority.increase(&before[0], &tot_conns), None);
}

#[test]
fn the_connections_reader_reads_the_samples_of_each_driver_alike() {
    let tmstat = joined(Driver::Tmstat);
    let tmctl = joined(Driver::Tmctl);
    let read = |joined: &Joined| {
        let mut connections = stats::Connections::read(&joined.samples);
        connections.sort_by(|a, b| a.object.cmp(&b.object));
        connections
            .into_iter()
            .map(|c| (c.object, c.clientside, c.serverside))
            .collect::<Vec<_>>()
    };
    let from_tmstat = read(&tmstat);
    assert_eq!(from_tmstat, read(&tmctl));
    let (_, clientside, serverside) = &from_tmstat[0];
    // A pool member has only the side of the servers.
    assert!(clientside.is_none());
    let serverside = serverside.as_ref().unwrap();
    assert_eq!(serverside.current, Some(3));
    assert_eq!(serverside.maximum, Some(9));
    assert_eq!(serverside.total, Some(41));
    assert_eq!(serverside.bytes_in, Some(1_000));
}

/// The timing of one event of `/P/r`: event, priority, executions,
/// failures, aborts, and minimum, mean and maximum cycles.
type Timing = (&'static str, u64, u64, u64, u64, u64, u64, u64);

const TIMING: [Timing; 2] = [
    ("HTTP_REQUEST", 500, 120, 1, 0, 900, 1_400, 9_000),
    ("RULE_INIT", 500, 1, 0, 0, 3_000, 3_000, 3_000),
];

fn rule_view() -> View {
    let bytes = Arc::new(Bytes::new("bigip.conf", SAVED.as_bytes().to_vec()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let keys = vec![ObjectRef::new("ltm/rule", "/P/r")];
    load(&Call::new(), "east-a", &codec, &Read::keys(keys)).unwrap()
}

#[test]
fn the_timing_reader_reads_rest_and_tmsh_alike() {
    let view = rule_view();
    let kind = bigip_object::Kind::new("ltm/rule");
    let mut entries = serde_json::Map::new();
    let mut text = String::new();
    for (event, priority, executions, failures, aborts, min, avg, max) in TIMING {
        entries.insert(
            format!("https://localhost/mgmt/tm/ltm/rule/~P~r:{event}/stats"),
            json!({"nestedStats": {"entries": {
                "tmName": {"description": "/P/r"},
                "eventType": {"description": event},
                "priority": {"value": priority},
                "totalExecutions": {"value": executions},
                "failures": {"value": failures},
                "aborts": {"value": aborts},
                "minCycles": {"value": min},
                "avgCycles": {"value": avg},
                "maxCycles": {"value": max},
            }}}),
        );
        let _ = write!(
            text,
            "ltm rule /P/r:{event} {{\n    tm-name /P/r\n    event-type {event}\n    priority \
             {priority}\n    total-executions {executions}\n    failures {failures}\n    aborts \
             {aborts}\n    min-cycles {min}\n    avg-cycles {avg}\n    max-cycles {max}\n}}\n"
        );
    }
    let of = statistics().rows_of(&kind).unwrap();
    let rest = stats::join(
        &view,
        &kind,
        &stats::rest_rows(&json!({"entries": entries})),
        &reading(Driver::Rest),
    )
    .unwrap();
    let tmsh = stats::join(
        &view,
        &kind,
        &stats::tmsh_rows(of, &text).unwrap(),
        &reading(Driver::Tmsh),
    )
    .unwrap();
    let rule = ObjectRef::new("ltm/rule", "/P/r");
    let from_rest = stats::RuleTiming::read(&rest.samples, &rule).unwrap();
    let from_tmsh = stats::RuleTiming::read(&tmsh.samples, &rule).unwrap();
    assert_eq!(from_rest.events, from_tmsh.events);
    let request = &from_rest.events[0];
    assert_eq!(&*request.event, "HTTP_REQUEST");
    assert_eq!(request.executions, Some(120));
    assert_eq!(request.max_cycles, Some(9_000));
    assert_eq!(from_rest.events.len(), 2);
}

/// Each kind of the lab's pack: a row for one virtual server goes to its object,
/// and each value has the type of its sort.
#[test]
fn a_row_of_each_kind_has_typed_values_and_a_key() {
    let (mut checked, mut with_tmsh) = (0, 0);
    for kind in statistics().kinds() {
        let of = statistics().rows_of(kind).unwrap();
        if of.table.is_some() || of.owner.is_some() {
            continue;
        }
        checked += 1;
        let object = Input::new(kind.clone(), "/P/one");
        let view = View::build(
            "east",
            &Schema::default(),
            Coverage::Everything,
            vec![object],
        );
        let view = view.unwrap();
        let mut row = json!({"tmName": {"description": "/P/one"}});
        let mut shown = String::new();
        let (mut wanted, mut in_tmsh) = (BTreeMap::new(), BTreeMap::new());
        for one in statistics().of(kind) {
            let name = &*one.forms[&Driver::Rest].name;
            let value = if one.sort.is_number() {
                row[name] = json!({"value": 7});
                Value::Integer(7)
            } else {
                row[name] = json!({"description": "/P/web"});
                Value::Text("/P/web".into())
            };
            if let Some(form) = one.forms.get(&Driver::Tmsh) {
                writeln!(shown, "    {} {value}", form.name).unwrap();
                in_tmsh.insert(one.id.clone(), value.clone());
            }
            wanted.insert(one.id.clone(), value);
        }
        if let Some(header) = &of.tmsh_header {
            let text = format!("{header} P/one {{\n{shown}}}\n");
            let rows = stats::tmsh_rows(of, &text).unwrap();
            let joined = stats::join(&view, kind, &rows, &reading(Driver::Tmsh)).unwrap();
            assert_eq!(joined.samples[0].values, in_tmsh, "{kind}");
            with_tmsh += 1;
        }
        let reply =
            json!({"entries": {"https://localhost/one/stats": {"nestedStats": {"entries": row}}}});
        let joined = stats::join(
            &view,
            kind,
            &stats::rest_rows(&reply),
            &reading(Driver::Rest),
        );
        let joined = joined.unwrap();
        assert_eq!(
            (&joined.unjoined[..], &joined.refused[..]),
            (&[][..], &[][..]),
            "{kind}"
        );
        assert_eq!(joined.samples[0].values, wanted, "{kind}");
        assert_eq!(joined.samples[0].object.name.as_deref(), Some("/P/one"));
    }
    assert!(checked > 80 && with_tmsh > 70, "{checked} {with_tmsh}");
}

/// The name of an interface has no folder.
#[test]
fn a_row_of_an_interface_goes_to_its_object() {
    let kind = Kind::new("net/interface");
    let of = statistics().rows_of(&kind).unwrap();
    let object = Input::new(kind.clone(), "1.1");
    let view = View::build(
        "east",
        &Schema::default(),
        Coverage::Everything,
        vec![object],
    );
    let text = "net interface 1.1 {\n    counters.bits-in 7\n}\n";
    let rows = stats::tmsh_rows(of, text).unwrap();
    let joined = stats::join(&view.unwrap(), &kind, &rows, &reading(Driver::Tmsh)).unwrap();
    assert_eq!(joined.samples[0].object.name.as_deref(), Some("1.1"));
}
