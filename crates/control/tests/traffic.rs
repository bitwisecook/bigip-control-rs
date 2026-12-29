// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The traffic commit point of an estate: each device changes the idle
//! cohort, and one switch on the DNS device moves the traffic last.

use bigip_control::blocking::{
    self, Cohort, Estate, EstateGuarantee, EstateState, Phase, Providers, ServingPath, Stage,
};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Value, pool};
use bigip_transport_fixture::{BASE_MAC, Device, LIST_DEVICES, list_devices};

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WIDE_IP: &str = "/P/shop.example";
const BLUE: &str = "/P/shop_blue";
const GREEN: &str = "/P/shop_green";

/// Two devices, each with a blue and a green virtual server, and a DNS
/// device whose wide IP sends traffic to blue. With `dns_on_a`, the first
/// device is also the DNS device.
fn estate(dns_on_a: bool) -> Result<(Estate, [Device; 3]), Error> {
    let devices = [
        Device::with_pool(POOL, &[(WEB1, 2)]),
        Device::with_pool(POOL, &[(WEB1, 2)]),
        Device::default(),
    ];
    for device in &devices[..2] {
        device.add_virtual("/P/vs_blue", &["/Common/http"]);
        device.add_virtual("/P/vs_green", &["/Common/http"]);
    }
    let dns = if dns_on_a { &devices[0] } else { &devices[2] };
    dns.add_wide_ip(WIDE_IP, &[(BLUE, true), (GREEN, false)]);
    let adaptor = blocking::Adaptor::open(
        [
            (
                "east-a",
                RestDriver::new(Connection::exchange(devices[0].clone())),
            ),
            (
                "east-b",
                RestDriver::new(Connection::exchange(devices[1].clone())),
            ),
            (
                "dns",
                RestDriver::new(Connection::exchange(devices[2].clone())),
            ),
        ],
        Providers::in_memory(),
    )?;
    let cohort = |pool: &str, virtual_server: &str| Cohort {
        pool: pool.into(),
        listeners: vec![
            ("east-a".into(), virtual_server.into()),
            ("east-b".into(), virtual_server.into()),
        ],
    };
    let path = ServingPath {
        name: "shop".into(),
        dns: if dns_on_a { "east-a" } else { "dns" }.into(),
        wide_ip: WIDE_IP.into(),
        cohorts: [cohort(BLUE, "/P/vs_blue"), cohort(GREEN, "/P/vs_green")],
    };
    Ok((Estate::new(adaptor, vec![]).serving(vec![path]), devices))
}

fn both() -> Stage {
    Stage {
        name: "all".into(),
        devices: vec!["east-a".into(), "east-b".into()],
    }
}

/// The lock and token data groups on a device.
fn locks(device: &Device) -> usize {
    device
        .state()
        .data_groups
        .keys()
        .filter(|name| name.contains("bigip_lock_") || name.contains("bigip_held_"))
        .count()
}

fn ratio(device: &Device) -> i64 {
    device.ratio(POOL, WEB1).unwrap_or_default()
}

fn set_ratio(tx: &mut blocking::EstateTransaction, value: i64) -> Result<(), Error> {
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(value);
        });
    })
}

#[test]
fn the_switch_of_the_wide_ip_moves_the_traffic_after_every_device() -> Result<(), Error> {
    for dns_on_a in [false, true] {
        let (estate, [a, b, dns]) = estate(dns_on_a)?;
        let dns = if dns_on_a { a.clone() } else { dns };
        let call = Call::new();
        let mut tx = estate.transaction(&format!("release-{dns_on_a}"), &both());
        assert_eq!(
            tx.guarantee(),
            EstateGuarantee::AtomicForTraffic {
                paths: vec!["shop".into()]
            }
        );
        let plans = tx.cohorts(&call)?;
        assert_eq!(
            (plans[0].live.pool.as_str(), plans[0].idle.pool.as_str()),
            (BLUE, GREEN)
        );
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let status = prepared.status();
        assert_eq!(
            status
                .participants
                .iter()
                .map(|p| p.0.as_str())
                .collect::<Vec<_>>(),
            ["east-a", "east-b", "traffic:shop"]
        );
        // Before the decision, traffic is on blue and nothing changed.
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        let id = prepared.id().to_owned();
        let outcomes = prepared.commit(&call)?;
        assert_eq!(
            outcomes.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(),
            ["east-a", "east-b", "traffic:shop"]
        );
        assert_eq!((ratio(&a), ratio(&b)), (6, 6));
        assert!(!dns.gtm_pool_enabled(BLUE) && dns.gtm_pool_enabled(GREEN));
        let status = estate.status(&id)?;
        assert_eq!(status.state, EstateState::Committed);
        assert!(status.participants.iter().all(|p| p.1 == Phase::Switched));
        // The revert of the traffic switch moves the traffic back.
        assert!(outcomes[2].1.revert(&call)?.is_committed());
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
    }
    Ok(())
}

#[test]
fn a_refusal_after_the_decision_leaves_the_traffic_on_the_live_cohort() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-refused", &both());
    set_ratio(&mut tx, 7)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    for _ in 0..8 {
        b.fault("PATCH", "/mgmt/tm/transaction/", false);
    }
    let error = prepared.commit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.partial");
    b.clear_faults();
    // The policy revert switched a back; the traffic never moved.
    assert_eq!((ratio(&a), ratio(&b)), (2, 2));
    assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
    let status = estate.status(&id)?;
    assert_eq!(status.state, EstateState::Partial);
    assert_eq!(
        status.participants,
        [
            ("east-a".into(), Phase::Reverted),
            ("east-b".into(), Phase::Refused),
            ("traffic:shop".into(), Phase::Aborted)
        ]
    );
    assert_eq!(locks(&dns), 0, "the traffic switch gave up its locks");
    Ok(())
}

#[test]
fn a_change_of_the_live_cohort_is_refused_before_any_lock() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-live", &both());
    tx.edit_each(|_, t| {
        t.set(
            &ObjectRef::new("ltm/virtual", "/P/vs_blue"),
            &["description"],
            Value::Text("new".into()),
        );
    })?;
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.live-path");
    assert!(error.problem().message.contains("/P/vs_blue on east-a"));
    assert_eq!((locks(&a), locks(&b), locks(&dns)), (0, 0, 0));
    Ok(())
}

#[test]
fn a_path_with_two_enabled_pools_has_no_commit_point() -> Result<(), Error> {
    let (estate, [_, _, dns]) = estate(false)?;
    dns.add_wide_ip("/P/other.example", &[(GREEN, true)]);
    // The second wide IP adds nothing; green is enabled now by hand.
    let adaptor = estate.adaptor().clone();
    let mut fix = adaptor.device("dns")?.transaction(Some("enable-green"));
    fix.set(
        &ObjectRef::new("gtm/pool/a", GREEN),
        &["enabled"],
        Value::Flag(true),
    );
    let call = Call::new();
    assert!(fix.commit(&call)?.is_committed());
    let mut tx = estate.transaction("release-two", &both());
    set_ratio(&mut tx, 3)?;
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.cohorts");
    Ok(())
}

#[test]
fn a_traffic_switch_in_doubt_is_completed_by_recovery() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-doubt", &both());
    set_ratio(&mut tx, 8)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    // The reply of the traffic switch is lost after the device ran it.
    dns.fault("PATCH", "/mgmt/tm/transaction/", true);
    assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
    let status = estate.status(&id)?;
    assert_eq!(
        status.participants[2],
        ("traffic:shop".into(), Phase::InDoubt)
    );
    let recovered = estate.recover(&call)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].state, EstateState::Committed);
    assert_eq!((ratio(&a), ratio(&b)), (8, 8));
    assert!(!dns.gtm_pool_enabled(BLUE) && dns.gtm_pool_enabled(GREEN));
    Ok(())
}

#[test]
fn an_estate_without_a_serving_path_shows_the_mixed_interval() {
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(Device::default())),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let tx = Estate::new(adaptor, vec![]).transaction("r", &both());
    assert_eq!(
        tx.guarantee(),
        EstateGuarantee::MixedVersions {
            order: vec!["east-a".into(), "east-b".into()]
        }
    );
    assert_eq!(tx.guarantee().as_str(), "mixed-versions");
}

mod sync_group {
    use super::*;
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
    };

    use bigip_control::baseline::ha::{GroupAudit, Revision};
    use bigip_control::blocking::{Driver, ReleasePolicy};
    use bigip_control::driver::tmsh::TmshDriver;
    use bigip_control::{Class, Delivery, Problem};
    use bigip_transport::{
        HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest, lost_reply,
    };
    use serde_json::json;

    const A: &str = "/Common/one";
    const B: &str = "/Common/two";
    const GROUP: &str = "/Common/pair";
    const FLOATING: &str = "/Common/traffic-group-1";

    fn revision(id: u64) -> Revision {
        Revision {
            originator: A.into(),
            id,
            device_data_id: 7,
            timestamp: 7_721_504_115_610_505_300 + id,
        }
    }

    fn audit() -> GroupAudit {
        GroupAudit {
            group: GROUP.into(),
            peers: BTreeMap::from([("east-a".into(), A.into()), ("east-b".into(), B.into())]),
            expected: revision(10),
        }
    }

    struct Ha {
        writer: Device,
        refusal: Device,
        later: Arc<Independent>,
        successor: Arc<Independent>,
        block_dns_cleanup: AtomicBool,
        converged: AtomicBool,
        restoring: AtomicBool,
        forward_ack: AtomicBool,
        reverse_converged: AtomicBool,
        lose_inverse_reply: AtomicBool,
        block_writer_replies: AtomicBool,
        inverse_sends: AtomicU32,
        pushes: AtomicU32,
        active_b: AtomicBool,
        unready_b: AtomicBool,
        split: AtomicBool,
        markers_advance_revision: AtomicBool,
        markers_changed_revision: AtomicBool,
        outside: Outside,
    }

    /// Another writer, with no journal of its own: it changes the pool right
    /// after the request with the number `after` of a revert.
    #[derive(Default)]
    struct Outside {
        after: AtomicU32,
        seen: AtomicU32,
        done: AtomicBool,
        requests: std::sync::Mutex<Vec<String>>,
    }

    impl Outside {
        fn note(&self, ha: &Ha, what: String) {
            let after = self.after.load(SeqCst);
            if after == 0 || !ha.restoring.load(SeqCst) {
                return;
            }
            self.requests.lock().unwrap().push(what);
            if self.seen.fetch_add(1, SeqCst) + 1 == after {
                set_outside(&ha.writer, 5);
                self.done.store(true, SeqCst);
            }
        }
    }

    fn set_outside(device: &Device, ratio: i64) {
        let mut state = device.state();
        let pool = state.pools.get_mut(POOL).unwrap();
        pool.members.get_mut(WEB1).unwrap().ratio = ratio;
        pool.generation += 1;
    }

    struct WriterExchange(Arc<Ha>);

    impl HttpExchange for WriterExchange {
        fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let ha = &self.0;
            let inverse = ha.restoring.load(SeqCst)
                && request.method == "PATCH"
                && request.path.starts_with("/mgmt/tm/transaction/");
            if inverse {
                ha.inverse_sends.fetch_add(1, SeqCst);
            }
            if ha.block_writer_replies.load(SeqCst) {
                return Err(lost_reply("writer readback is temporarily unavailable"));
            }
            let reply = ha.writer.exchange(call, request)?;
            ha.outside
                .note(ha, format!("{} {}", request.method, request.path));
            if inverse && ha.lose_inverse_reply.swap(false, SeqCst) {
                assert_eq!(ratio(&ha.writer), 2);
                ha.block_writer_replies.store(true, SeqCst);
                return Err(lost_reply("the inverse applied and its reply was lost"));
            }
            Ok(reply)
        }
    }

    struct Independent {
        device: Device,
        lose_inverse_reply: AtomicBool,
        block_replies: AtomicBool,
        inverse_sends: AtomicU32,
    }

    impl Independent {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                device: Device::with_pool(POOL, &[(WEB1, 2)]),
                lose_inverse_reply: AtomicBool::new(false),
                block_replies: AtomicBool::new(false),
                inverse_sends: AtomicU32::new(0),
            })
        }
    }

    struct IndependentExchange(Arc<Independent>);

    impl HttpExchange for IndependentExchange {
        fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let independent = &self.0;
            let inverse = request.method == "PATCH"
                && request.path.starts_with("/mgmt/tm/transaction/")
                && (independent.inverse_sends.load(SeqCst) != 0 || ratio(&independent.device) == 6);
            if inverse {
                independent.inverse_sends.fetch_add(1, SeqCst);
            }
            if independent.block_replies.load(SeqCst) {
                return Err(lost_reply(
                    "independent readback is temporarily unavailable",
                ));
            }
            let reply = independent.device.exchange(call, request)?;
            if inverse && independent.lose_inverse_reply.swap(false, SeqCst) {
                assert_eq!(ratio(&independent.device), 2);
                independent.block_replies.store(true, SeqCst);
                return Err(lost_reply(
                    "the independent inverse applied and its reply was lost",
                ));
            }
            Ok(reply)
        }
    }

    struct DnsExchange {
        ha: Arc<Ha>,
        device: Device,
    }

    impl HttpExchange for DnsExchange {
        fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            if self.ha.block_dns_cleanup.load(SeqCst) {
                return Err(bigip_transport::not_sent(
                    "the DNS participant is temporarily unreachable",
                ));
            }
            self.device.exchange(call, request)
        }
    }

    struct Peer {
        ha: Arc<Ha>,
        local: &'static str,
    }

    impl TmshCarrier for Peer {
        fn protects_replies(&self) -> bool {
            true
        }

        fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
            let reply = if request.command.as_deref() == Some(LIST_DEVICES) {
                Ok(TmshReply {
                    exit: Some(0),
                    stdout: list_devices(BASE_MAC),
                    ..TmshReply::default()
                })
            } else {
                self.answer(request)
            }?;
            let command = request.command.as_deref().unwrap_or_default();
            self.ha
                .outside
                .note(&self.ha, format!("{} tmsh {command:.40}", self.local));
            Ok(reply)
        }
    }

    impl Peer {
        fn answer(&self, request: &TmshRequest) -> Result<TmshReply, Problem> {
            let command = request.command.as_deref().unwrap();
            let stdout = if command == "show sys version" {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            } else if command == "show /sys mcp-state" {
                "-----------------------\nSys::mcpd State:\n-----------------------\nRunning Phase       running\n".into()
            } else if command == "show /sys ready field-fmt" {
                let ready = if self.local == B && self.ha.unready_b.load(SeqCst) {
                    "no"
                } else {
                    "yes"
                };
                format!("sys ready {{\n config-ready {ready}\n}}\n")
            } else if command.starts_with("cd / ; show cm traffic-group ") {
                let active_b = self.ha.active_b.load(SeqCst)
                    && (!self.ha.split.load(SeqCst) || self.local == B);
                let state = |device| {
                    if (device == B) == active_b {
                        "active"
                    } else {
                        "standby"
                    }
                };
                let mut output = String::new();
                for name in [A, B] {
                    writeln!(output,
                        "cm traffic-group {FLOATING}:{name} {{\n device-name {name}\n failover-state {}\n traffic-group {FLOATING}\n}}",
                        state(name),
                    ).unwrap();
                }
                output
            } else if command.starts_with("run /cm config-sync to-group ") {
                assert_eq!(self.local, A);
                let forward_ack = self.ha.forward_ack.load(SeqCst);
                let ratio = ratio(&self.ha.writer);
                if forward_ack && ratio == 6 {
                    assert_eq!(self.ha.pushes.fetch_add(1, SeqCst), 0);
                    self.ha.converged.store(true, SeqCst);
                    self.ha.restoring.store(true, SeqCst);
                    return Ok(TmshReply {
                        exit: Some(0),
                        ..TmshReply::default()
                    });
                }
                if self.ha.outside.done.load(SeqCst) {
                    self.ha.pushes.fetch_add(1, SeqCst);
                    return Err(lost_reply("the push of a changed group has no reply"));
                }
                let expected_ratio = if self.ha.restoring.load(SeqCst) { 2 } else { 6 };
                assert_eq!(ratio, expected_ratio);
                assert_eq!(self.ha.pushes.fetch_add(1, SeqCst), u32::from(forward_ack));
                return Err(Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "fixture lost the push reply",
                )
                .delivered(Delivery::MaybeDelivered));
            } else {
                assert!(command.starts_with("run util bash"));
                if self.ha.markers_advance_revision.load(SeqCst) && locks(&self.ha.writer) > 0 {
                    self.ha.markers_changed_revision.store(true, SeqCst);
                }
                let restoring = self.ha.restoring.load(SeqCst);
                let writer = if ratio(&self.ha.writer) == 5 {
                    13
                } else if restoring && ratio(&self.ha.writer) == 2 {
                    12
                } else if ratio(&self.ha.writer) == 6
                    || self.ha.markers_changed_revision.load(SeqCst)
                {
                    11
                } else {
                    10
                };
                let converged = if self.ha.forward_ack.load(SeqCst) && writer == 12 {
                    self.ha.reverse_converged.load(SeqCst)
                } else {
                    self.ha.converged.load(SeqCst)
                };
                let peer = if converged {
                    writer
                } else if restoring {
                    11
                } else {
                    10
                };
                let report = json!({
                    "devices": format!("cm device {} {{\n self-device true\n}}\n", self.local),
                    "groups": format!("cm device-group {GROUP} {{\n auto-sync disabled\n full-load-on-sync false\n type sync-failover\n devices {{\n {A} {{ }}\n {B} {{ }}\n }}\n}}"),
                    "rows": [
                        {"group": GROUP, "device": A, "revision": revision(writer)},
                        {"group": GROUP, "device": B, "revision": revision(peer)},
                    ],
                });
                format!("{report}\n\n__bigip_shell_status=0\n")
            };
            Ok(TmshReply {
                stdout,
                exit: Some(0),
                ..TmshReply::default()
            })
        }
    }

    struct Directory(std::path::PathBuf);

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn lab_devices() -> (Arc<Ha>, Device, Device) {
        let writer = Device::with_pool(POOL, &[(WEB1, 2)]);
        let peer = Device::with_pool(POOL, &[(WEB1, 2)]);
        let dns = Device::default();
        dns.add_wide_ip(WIDE_IP, &[(BLUE, true), (GREEN, false)]);
        let ha = Arc::new(Ha {
            writer: writer.clone(),
            refusal: Device::with_pool(POOL, &[(WEB1, 2)]),
            later: Independent::new(),
            successor: Independent::new(),
            block_dns_cleanup: AtomicBool::new(false),
            converged: AtomicBool::new(false),
            restoring: AtomicBool::new(false),
            forward_ack: AtomicBool::new(false),
            reverse_converged: AtomicBool::new(false),
            lose_inverse_reply: AtomicBool::new(false),
            block_writer_replies: AtomicBool::new(false),
            inverse_sends: AtomicU32::new(0),
            pushes: AtomicU32::new(0),
            active_b: AtomicBool::new(false),
            unready_b: AtomicBool::new(false),
            split: AtomicBool::new(false),
            markers_advance_revision: AtomicBool::new(false),
            markers_changed_revision: AtomicBool::new(false),
            outside: Outside::default(),
        });
        writer.add_virtual("/P/blue", &["/Common/http"]);
        (ha, peer, dns)
    }

    fn lab(journal: &std::path::Path) -> Result<(Estate, Arc<Ha>, Device, Device), Error> {
        let (ha, peer, dns) = lab_devices();
        let estate = connect(journal, &ha, &peer, &dns)?;
        Ok((estate, ha, peer, dns))
    }

    fn connect(
        journal: &std::path::Path,
        ha: &Arc<Ha>,
        peer: &Device,
        dns: &Device,
    ) -> Result<Estate, Error> {
        let drivers = |connection: Connection, name| {
            Driver::from([
                RestDriver::new(connection).into(),
                TmshDriver::new(Connection::tmsh(Peer {
                    ha: Arc::clone(ha),
                    local: name,
                }))
                .into(),
            ])
        };
        let adaptor = blocking::Adaptor::open(
            [
                (
                    "east-a",
                    drivers(Connection::exchange(WriterExchange(Arc::clone(ha))), A),
                ),
                ("east-b", drivers(Connection::exchange(peer.clone()), B)),
                (
                    "refusal",
                    Driver::from(RestDriver::new(Connection::exchange(ha.refusal.clone()))),
                ),
                (
                    "later",
                    Driver::from(RestDriver::new(Connection::exchange(IndependentExchange(
                        Arc::clone(&ha.later),
                    )))),
                ),
                (
                    "successor",
                    Driver::from(RestDriver::new(Connection::exchange(IndependentExchange(
                        Arc::clone(&ha.successor),
                    )))),
                ),
                (
                    "dns",
                    Driver::from(RestDriver::new(Connection::exchange(DnsExchange {
                        ha: Arc::clone(ha),
                        device: dns.clone(),
                    }))),
                ),
            ],
            Providers::journal(journal)?,
        )?;
        Ok(serving_estate(adaptor))
    }

    fn serving_estate(adaptor: blocking::Adaptor) -> Estate {
        let cohorts = [
            Cohort {
                pool: BLUE.into(),
                listeners: vec![("east-b".into(), "/P/blue".into())],
            },
            Cohort {
                pool: GREEN.into(),
                listeners: vec![("east-b".into(), "/P/green".into())],
            },
        ];
        Estate::new(adaptor, vec![]).serving(vec![ServingPath {
            name: "shop".into(),
            dns: "dns".into(),
            wide_ip: WIDE_IP.into(),
            cohorts,
        }])
    }

    fn stage() -> Stage {
        Stage {
            name: "edge".into(),
            devices: vec!["east-a".into()],
        }
    }

    #[test]
    fn a_journaled_config_sync_retry_cannot_be_reverted_locally() -> Result<(), Error> {
        use bigip_execution::estate::{EstateRecord, SyncParticipant};
        use bigip_execution::{FileStore, Store};

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-group-retry-revert-{}", std::process::id())),
        );
        let (estate, ha, _, _) = lab(&directory.0)?;
        let call = Call::new();
        let mut retry = estate
            .adaptor()
            .device("east-a")?
            .transaction(Some("group-writer/retry"));
        retry.edit(&pool(POOL), |pool| {
            pool.member(WEB1).set_ratio(6);
        });
        let outcome = retry.commit(&call)?;
        assert!(outcome.is_committed());

        // Model the durable metadata of a completed coordinated retry. This
        // checks the local revert gate without qualifying group retries.
        let mut record = EstateRecord::new(
            "release",
            "edge",
            ReleasePolicy::Retry,
            &[("east-a".into(), "group-writer".into())],
        );
        record.state = EstateState::Committed;
        record.decision = Some(1);
        let participant = &mut record.participants[0];
        participant.phase = Phase::Switched;
        participant.run = Some("run-initial".into());
        participant.retries.push(outcome.run().id().into());
        participant.sync = Some(SyncParticipant {
            before: audit(),
            traffic_group: Some(FLOATING.into()),
            expected: Some(revision(11)),
            evidence: None,
            serving: None,
        });
        FileStore::open(&directory.0)?.put_estate(&record)?;

        let error = outcome.revert(&call).unwrap_err();
        assert_eq!(error.problem().class, Class::Unsupported);
        assert_eq!(error.problem().code, "bigip.revert.unit");
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ha.pushes.load(SeqCst), 0);
        Ok(())
    }

    #[test]
    fn refuses_a_dns_switch_on_either_config_sync_peer() -> Result<(), Error> {
        for dns in ["east-a", "east-b"] {
            let (estate, _) = estate(false)?;
            let estate = estate.serving(vec![ServingPath {
                name: "shop".into(),
                dns: dns.into(),
                wide_ip: WIDE_IP.into(),
                cohorts: [
                    Cohort {
                        pool: BLUE.into(),
                        listeners: vec![("east-a".into(), "/P/vs_blue".into())],
                    },
                    Cohort {
                        pool: GREEN.into(),
                        listeners: vec![("east-a".into(), "/P/vs_green".into())],
                    },
                ],
            }]);
            let mut tx = estate.transaction("dns-overlap", &stage());
            let Err(error) = tx.policy(ReleasePolicy::Hold).sync_group(
                "east-a",
                audit(),
                Some(FLOATING.into()),
                true,
            ) else {
                panic!("a DNS writer on a ConfigSync peer must be refused");
            };
            assert_eq!(error.problem().class, Class::Invalid);
            assert_eq!(error.problem().code, "bigip.estate.violations");
            assert!(
                error
                    .problem()
                    .message
                    .contains("overlapping device or DNS")
            );
        }
        Ok(())
    }

    #[test]
    fn previews_the_group_and_refuses_a_live_virtual_on_a_receiving_peer() -> Result<(), Error> {
        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-group-preview-{}", std::process::id())),
        );
        let (estate, _, _, dns) = lab(&directory.0)?;
        let call = Call::new();
        let mut tx = estate.transaction("release", &stage());
        tx.policy(ReleasePolicy::Hold).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        assert!(tx.preview_sync_groups(&call)?[0].1.converged);
        assert!(matches!(
            tx.guarantee(),
            EstateGuarantee::MixedVersions { .. }
        ));
        tx.edit_each(|_, draft| {
            draft.set(
                &ObjectRef::new("ltm/virtual", "/P/blue"),
                &["description"],
                Value::Text("new".into()),
            );
        })?;
        let error = tx.prepare(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.estate.live-path");
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(all(fixture_config_sync, not(fixture_deferred_switch))),
        ignore = "needs the config sync push without the deferred group switch"
    )]
    fn a_prepare_that_advances_the_writer_revision_blocks_the_retry_decision() -> Result<(), Error>
    {
        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-group-retry-drift-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.markers_advance_revision.store(true, SeqCst);
        let call = Call::new();
        let mut tx = estate.transaction("release", &stage());
        tx.policy(ReleasePolicy::Retry).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        assert!(tx.preview_sync_groups(&call)?[0].1.converged);
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        assert!(locks(&ha.writer) > 0);

        let error = prepared.commit(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.preview.changed");
        let status = estate.status(&id)?;
        assert!(ha.markers_changed_revision.load(SeqCst));
        assert_eq!(status.state, EstateState::Aborted);
        assert!(!status.decided);
        assert_eq!((ratio(&ha.writer), ratio(&peer)), (2, 2));
        assert_eq!(locks(&ha.writer), 0);
        assert_eq!(ha.pushes.load(SeqCst), 0);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(not(fixture_config_sync), ignore = "needs the config sync push")]
    fn recovery_before_the_decision_releases_the_group_reservation() -> Result<(), Error> {
        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-group-abort-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        let call = Call::new();
        let mut tx = estate.transaction("release", &stage());
        let deferred = cfg!(fixture_deferred_switch);
        let policy = if deferred {
            ReleasePolicy::Retry
        } else {
            ReleasePolicy::Hold
        };
        let before = ha.writer.state().log.len();
        tx.policy(policy)
            .sync_group("east-a", audit(), Some(FLOATING.into()), true)?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        drop(prepared);
        drop(tx);
        drop(estate);

        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        let recovered = reopened.recover(&call)?;
        assert_eq!(recovered[0].id, id);
        assert_eq!(recovered[0].state, EstateState::Aborted);
        assert_eq!(ha.pushes.load(SeqCst), 0);
        if deferred {
            assert!(
                ha.writer.state().log[before..]
                    .iter()
                    .all(|(method, _)| method == "GET")
            );
        }
        assert_eq!(ratio(&ha.writer), 2);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));

        let mut update = reopened
            .adaptor()
            .device("east-b")?
            .transaction(Some("after-abort"));
        update.edit(&pool(POOL), |pool| {
            pool.member(WEB1).set_ratio(22);
        });
        assert!(update.commit(&call)?.is_committed());
        assert_eq!(ratio(&peer), 22);
        Ok(())
    }

    #[test]
    fn compensation_decision_prevents_forward_dispatch_after_restart() -> Result<(), Error> {
        use bigip_execution::estate::Compensation;
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-compensation-restart-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        let call = Call::new();
        let mut tx = estate.transaction("release", &stage());
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id();
        let store = FileStore::open(&directory.0)?;
        let mut record = store.get_estate(id)?.unwrap();
        assert!(record.compensation.is_none());
        let writer = record.participants[0].run.clone().unwrap();
        // Seed the decision a future compensation coordinator will journal.
        record.state = EstateState::Decided;
        record.decision = Some(1);
        record.compensation = Some(Compensation {
            refused_participant: 1,
        });
        store.put_estate(&record)?;

        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        let recovered = reopened.recover(&call)?;
        assert_eq!(recovered[0].state, EstateState::Decided);
        let after = store.get_estate(id)?.unwrap();
        assert_eq!(after.compensation, record.compensation);
        assert!(after.epoch > record.epoch);
        assert_eq!(store.get(&writer)?.unwrap().state, RunState::Prepared);
        assert_eq!(ratio(&ha.writer), 2);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(not(fixture_config_sync), ignore = "needs the config sync push")]
    fn recovers_one_reverse_config_sync_push_after_the_owned_inverse_commits() -> Result<(), Error>
    {
        use bigip_execution::estate::{Compensation, EstateRecord, SyncParticipant, sync_request};
        use bigip_execution::{FileStore, Store, config_sync};

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-restore-push-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        let call = Call::new();
        let writer = estate.adaptor().device("east-a")?;
        let mut forward = writer.transaction(Some("forward-writer"));
        forward.edit(&pool(POOL), |edit| {
            edit.member(WEB1).set_ratio(6);
        });
        let committed = forward.commit(&call)?;
        let mut target = audit();
        target.expected = revision(11);
        ha.converged.store(true, SeqCst);
        let evidence = estate.audit_config_sync(&call, &target)?;
        assert!(evidence.converged);
        let direct = cfg!(fixture_deferred_inverse);
        let bound = if direct {
            None
        } else {
            // Exercise the post-inverse handoff with only the push capability.
            let inverse = committed.revert(&call)?;
            assert!(inverse.is_committed());
            Some(inverse.run().id().to_owned())
        };

        // Seed the durable compensation branch; public Revert remains gated.
        let mut record = EstateRecord::new(
            "release",
            "restore",
            ReleasePolicy::Revert,
            &[
                ("east-a".into(), "forward-writer".into()),
                ("dns".into(), "cutover".into()),
            ],
        );
        record.state = EstateState::Decided;
        record.decision = Some(1);
        record.compensation = Some(Compensation {
            refused_participant: 1,
        });
        record.participants[0].phase = Phase::Switched;
        record.participants[0].run = Some(committed.run().id().into());
        record.participants[0].revert = bound;
        record.participants[0].sync = Some(SyncParticipant {
            before: audit(),
            traffic_group: Some(FLOATING.into()),
            expected: Some(revision(11)),
            evidence: Some(evidence),
            serving: Some("east-a".into()),
        });
        record.participants[1].phase = Phase::Refused;
        let store = FileStore::open(&directory.0)?;
        store.put_estate(&record)?;
        ha.restoring.store(true, SeqCst);
        ha.converged.store(false, SeqCst);
        let inverse_request = format!("revert-{}", committed.run().id());
        let inverse_id = bigip_execution::run_id(&inverse_request);
        if direct {
            ha.active_b.store(true, SeqCst);
            ha.split.store(true, SeqCst);
            assert_eq!(estate.recover(&call)?[0].state, EstateState::Decided);
            assert!(store.get(&inverse_id)?.is_none());
            assert_eq!(ratio(&ha.writer), 6);
            ha.active_b.store(false, SeqCst);
            ha.split.store(false, SeqCst);
        }
        assert_eq!(estate.recover(&call)?[0].state, EstateState::Decided);
        let pending = store.get_estate(&record.id)?.unwrap();
        let run = store.get(&inverse_id)?.unwrap();
        assert_eq!(run.state, bigip_execution::RunState::Committed);
        assert_eq!(ratio(&ha.writer), 2);
        if direct {
            assert_eq!(run.deferred_estate.as_deref(), Some(record.id.as_str()));
            assert_eq!(run.locks, []);
            assert_eq!(
                pending.participants[0].revert.as_deref(),
                Some(inverse_id.as_str())
            );
        }
        let reverse = pending.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(reverse.before.expected, revision(11));
        assert_eq!(reverse.expected, Some(revision(12)));
        let push = config_sync::id_for(&sync_request(&inverse_request));
        assert_eq!(
            store.get_config_sync(&push)?.unwrap().state,
            config_sync::State::Attempted
        );
        assert_eq!(ha.pushes.load(SeqCst), 1);

        drop(estate);
        verify_reverse_restart(&directory, &ha, &peer, &dns, &record.id, &call)
    }

    fn verify_reverse_restart(
        directory: &Directory,
        ha: &Arc<Ha>,
        peer: &Device,
        dns: &Device,
        id: &str,
        call: &Call,
    ) -> Result<(), Error> {
        use bigip_execution::{FileStore, Store};

        let store = FileStore::open(&directory.0)?;
        let reopened = connect(&directory.0, ha, peer, dns)?;
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        ha.active_b.store(true, SeqCst);
        ha.split.store(true, SeqCst);
        ha.converged.store(true, SeqCst);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        assert_eq!(
            store.get_estate(id)?.unwrap().participants[0].phase,
            Phase::Switched
        );
        ha.split.store(false, SeqCst);
        reopened.recover(call)?;
        let settled = store.get_estate(id)?.unwrap();
        let reverse = settled.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(settled.participants[0].phase, Phase::Reverted);
        assert_eq!(reverse.evidence.as_ref().unwrap().expected, revision(12));
        assert_eq!(reverse.serving.as_deref(), Some("east-b"));
        assert_eq!(settled.state, EstateState::Partial);
        assert_eq!(reopened.recover(call)?, []);
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        fixture_deferred_inverse,
        ignore = "needs an overlay without the deferred group inverse"
    )]
    fn grouped_revert_without_inverse_capability_leaves_every_participant_untouched()
    -> Result<(), Error> {
        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-capability-{}",
            std::process::id()
        )));
        let (estate, ha, _, dns) = lab(&directory.0)?;
        let call = Call::new();
        let mut tx = estate.transaction("group-revert-refused", &stage());
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let error = tx.prepare(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.qualify.capability");
        assert_eq!(ratio(&ha.writer), 2);
        assert!(
            ha.writer
                .state()
                .log
                .iter()
                .all(|(method, _)| method == "GET")
        );
        assert!(dns.state().log.iter().all(|(method, _)| method == "GET"));
        assert_eq!(estate.recover(&call)?, []);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn grouped_revert_records_later_refusal_and_recovers_the_reverse_after_restart()
    -> Result<(), Error> {
        use bigip_execution::FileStore;

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-grouped-revert-{}", std::process::id())),
        );
        let other_directory = Directory(
            std::env::temp_dir().join(format!("bigip-grouped-revert-other-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        let call = Call::new();

        // The second host has its own journal and no DNS switch. Prepare
        // both hosts against the same group revision.
        let other = connect(&other_directory.0, &ha, &peer, &dns)?;
        let other = Estate::new(other.adaptor().clone(), vec![]);
        let mut competing = other.transaction("group-revert-contender", &stage());
        competing.policy(ReleasePolicy::Retry).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut competing, 22)?;
        let contender = competing.prepare(&call)?;
        let contender_id = contender.id().to_owned();

        let mut tx = estate.transaction("group-revert", &stage());
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        assert_ne!(id, contender_id);
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(locks(&ha.writer), 0);
        dns.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
        let store = FileStore::open(&directory.0)?;
        assert_grouped_revert_pending(&store, &id)?;
        assert_revert_dispatches(&ha, &peer, &dns);

        let other_store = FileStore::open(&other_directory.0)?;
        assert_separate_journals(&store, &id, &other_store, &contender_id)?;

        // The reverse push has no known result. The second host cannot
        // use its old preview, or recover the first host's operation.
        let before = traffic_log_lengths(&ha, &peer, &dns);
        let error = contender.commit(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.preview.changed");
        assert_eq!(other.recover(&call)?, []);
        assert_traffic_reads_only(&ha, &peer, &dns, before);
        assert_revert_dispatches(&ha, &peer, &dns);

        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        ha.active_b.store(true, SeqCst);
        ha.reverse_converged.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Partial);
        assert_grouped_revert_settled(&store, &id)?;
        assert_eq!(reopened.recover(&call)?, []);
        assert_eq!(other.recover(&call)?, []);
        assert_revert_dispatches(&ha, &peer, &dns);
        Ok(())
    }

    fn assert_grouped_revert_pending(
        store: &bigip_execution::FileStore,
        id: &str,
    ) -> Result<(), Error> {
        use bigip_execution::{RunState, Store};

        let record = store.get_estate(id)?.unwrap();
        assert_eq!(record.compensation.as_ref().unwrap().refused_participant, 1);
        assert_eq!(record.participants[1].phase, Phase::Refused);
        assert!(record.first_failure.is_some());
        let group = &record.participants[0];
        let forward = store.get(group.run.as_deref().unwrap())?.unwrap();
        let inverse = store.get(group.revert.as_deref().unwrap())?.unwrap();
        assert_eq!(forward.state, RunState::Committed);
        assert_eq!(inverse.state, RunState::Committed);
        assert!(forward.locks.is_empty() && inverse.locks.is_empty());
        assert_eq!(group.sync.as_ref().unwrap().expected, Some(revision(11)));
        let reverse = group.revert_sync.as_ref().unwrap();
        assert_eq!(reverse.before.expected, revision(11));
        assert_eq!(reverse.expected, Some(revision(12)));
        Ok(())
    }

    fn assert_revert_dispatches(ha: &Ha, peer: &Device, dns: &Device) {
        // One inverse dispatch, one forward push and one reverse push.
        assert_eq!(ha.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        assert_eq!((ratio(&ha.writer), ratio(peer)), (2, 2));
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
    }

    fn assert_separate_journals(
        store: &bigip_execution::FileStore,
        id: &str,
        other_store: &bigip_execution::FileStore,
        contender_id: &str,
    ) -> Result<(), Error> {
        use bigip_execution::Store;

        assert_ne!(id, contender_id);
        assert!(other_store.get_estate(contender_id)?.is_some());
        assert!(other_store.get_estate(id)?.is_none());
        assert!(store.get_estate(contender_id)?.is_none());
        Ok(())
    }

    fn traffic_log_lengths(ha: &Ha, peer: &Device, dns: &Device) -> [usize; 3] {
        [&ha.writer, peer, dns].map(|device| device.state().log.len())
    }

    fn assert_traffic_reads_only(ha: &Ha, peer: &Device, dns: &Device, before: [usize; 3]) {
        for (device, start) in [&ha.writer, peer, dns].into_iter().zip(before) {
            let log = device.state().log[start..].to_vec();
            assert!(log.iter().all(|(method, _)| method == "GET"), "{log:?}");
        }
    }

    fn assert_grouped_revert_settled(
        store: &bigip_execution::FileStore,
        id: &str,
    ) -> Result<(), Error> {
        use bigip_execution::Store;

        let settled = store.get_estate(id)?.unwrap();
        assert_eq!(settled.participants[0].phase, Phase::Reverted);
        let reverse = settled.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(reverse.serving.as_deref(), Some("east-b"));
        let evidence = reverse.evidence.as_ref().unwrap();
        assert!(evidence.converged);
        assert_eq!(evidence.expected, revision(12));
        for (authority, local) in [("east-a", A), ("east-b", B)] {
            let status = &evidence.peers[authority];
            assert_eq!(status.local, local);
            assert_eq!(status.members[local], Some(revision(12)));
        }
        Ok(())
    }

    mod process_fixture;

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn a_person_ends_a_stage_whose_revert_stopped_for_another_writer() -> Result<(), Error> {
        let call = Call::new();
        let mut unsettled = 0;
        for after in 1.. {
            let directory = Directory(
                std::env::temp_dir()
                    .join(format!("bigip-estate-close-{after}-{}", std::process::id())),
            );
            let (estate, ha, peer, dns) = lab(&directory.0)?;
            ha.forward_ack.store(true, SeqCst);
            ha.outside.after.store(after, SeqCst);
            let mut tx = estate.transaction("outside", &stage());
            tx.policy(ReleasePolicy::Revert).sync_group(
                "east-a",
                audit(),
                Some(FLOATING.into()),
                true,
            )?;
            set_ratio(&mut tx, 6)?;
            let prepared = tx.prepare(&call)?;
            let id = prepared.id().to_owned();
            dns.fault("PATCH", "/mgmt/tm/transaction/", false);
            let error = prepared.commit(&call).unwrap_err();
            assert!(ha.outside.done.load(SeqCst), "no revert stopped");
            let change = |request: &str| {
                let mut tx = estate
                    .adaptor()
                    .device("east-b")?
                    .transaction(Some(request));
                tx.edit(&pool(POOL), |pool| {
                    pool.member(WEB1).set_ratio(5);
                });
                tx.commit(&call)
            };
            if !error.to_string().contains("just before the commit") {
                // The stage ends, unless its push has no known result.
                match estate.close(&call, &id, "dana", "keep 5") {
                    Ok(status) => {
                        assert_eq!(status.state, EstateState::Partial, "{after}");
                        assert!(change("after-the-end")?.is_committed(), "{after}");
                    }
                    Err(error) => {
                        assert_eq!(error.problem().code, "bigip.lock.held", "{after}");
                        assert!(error.to_string().contains("run sync-"), "{after}: {error}");
                        assert_eq!(estate.status(&id)?.closed, None);
                        unsettled += 1;
                    }
                }
                continue;
            }
            assert_eq!(ratio(&ha.writer), 5, "the value of the other writer");

            // No recovery finishes the stage, and it keeps both peers reserved.
            for _ in 0..2 {
                assert_eq!(estate.recover(&call)?[0].state, EstateState::Decided);
            }
            let held = change("while-decided").unwrap_err();
            assert_eq!(held.problem().code, "bigip.lock.held");

            let nobody = estate.close(&call, &id, " ", "keep 5").unwrap_err();
            assert_eq!(nobody.problem().class, Class::Invalid);
            let sent = (ha.inverse_sends.load(SeqCst), ha.pushes.load(SeqCst));
            let status = estate.close(&call, &id, "dana", "keep 5")?;
            assert_eq!(status.state, EstateState::Partial);
            let closed = status.closed.as_ref().unwrap();
            assert_eq!((&*closed.actor, &*closed.reason), ("dana", "keep 5"));

            // The end writes to no device, and a second end changes nothing.
            assert_eq!(ratio(&ha.writer), 5);
            assert_eq!(
                sent,
                (ha.inverse_sends.load(SeqCst), ha.pushes.load(SeqCst))
            );
            assert_eq!(estate.close(&call, &id, "lee", "again")?, status);
            assert_eq!(estate.recover(&call)?, []);

            assert!(change("after-the-end")?.is_committed());
            assert_eq!(ratio(&peer), 5);
            break;
        }
        assert!(unsettled > 0);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn a_group_revert_never_overwrites_another_writer() -> Result<(), Error> {
        let call = Call::new();
        let (mut lost, mut stopped) = (0, false);
        for after in 1.. {
            let directory = Directory(
                std::env::temp_dir().join(format!("bigip-outside-{after}-{}", std::process::id())),
            );
            let (estate, ha, _, dns) = lab(&directory.0)?;
            ha.forward_ack.store(true, SeqCst);
            ha.outside.after.store(after, SeqCst);
            let mut tx = estate.transaction("outside", &stage());
            tx.policy(ReleasePolicy::Revert).sync_group(
                "east-a",
                audit(),
                Some(FLOATING.into()),
                true,
            )?;
            set_ratio(&mut tx, 6)?;
            let prepared = tx.prepare(&call)?;
            dns.fault("PATCH", "/mgmt/tm/transaction/", false);
            let error = prepared.commit(&call).unwrap_err();
            assert!(matches!(error, Error::InDoubt(_)), "{after}: {error:?}");
            assert_ne!(error.problem().code, "bigip.estate.run", "{after}: {error}");
            let requests = ha.outside.requests.lock().unwrap().clone();
            let sent = ha.inverse_sends.load(SeqCst);
            if !ha.outside.done.load(SeqCst) {
                assert_eq!((ratio(&ha.writer), sent), (2, 1));
                assert_eq!(lost, 1, "only the commit request itself is open");
                assert!(stopped, "the error names the change of the other writer");
                break;
            }
            if ratio(&ha.writer) == 5 {
                stopped |= error.to_string().contains("just before the commit");
                continue;
            }
            lost += 1;
            assert!(
                requests[after as usize].starts_with("PATCH /mgmt/tm/transaction/"),
                "{after}: {requests:#?}"
            );
        }
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn a_lost_inverse_apply_reply_recovers_the_bound_write_without_replay() -> Result<(), Error> {
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-lost-group-inverse-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        ha.lose_inverse_reply.store(true, SeqCst);
        let call = Call::new();
        let mut tx = estate.transaction("lost-inverse", &stage());
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        dns.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));

        let store = FileStore::open(&directory.0)?;
        let record = store.get_estate(&id)?.unwrap();
        let participant = &record.participants[0];
        let inverse = participant.revert.as_deref().unwrap();
        assert_eq!(
            inverse,
            bigip_execution::run_id(&format!("revert-{}", participant.run.as_deref().unwrap()))
        );
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::InDoubt);
        assert!(participant.revert_sync.is_none());
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(ha.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::InDoubt);
        assert_eq!(ha.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        ha.block_writer_replies.store(false, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::Committed);
        let pending = store.get_estate(&id)?.unwrap();
        let restore = pending.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(restore.before.expected, revision(11));
        assert_eq!(restore.expected, Some(revision(12)));
        assert_eq!(ha.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 2);

        ha.active_b.store(true, SeqCst);
        ha.reverse_converged.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Partial);
        let settled = store.get_estate(&id)?.unwrap();
        assert_eq!(settled.participants[0].phase, Phase::Reverted);
        let restore = settled.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(restore.serving.as_deref(), Some("east-b"));
        assert_eq!(restore.evidence.as_ref().unwrap().expected, revision(12));
        assert_eq!(ha.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn grouped_revert_reopens_after_stopping_one_later_participant() -> Result<(), Error> {
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-stop-tail-{}",
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        let call = Call::new();
        let mut stage = stage();
        stage.devices.extend(["refusal".into(), "later".into()]);
        let mut tx = estate.transaction("revert-tail", &stage);
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        ha.refusal.fault("PATCH", "/mgmt/tm/transaction/", false);
        ha.block_dns_cleanup.store(true, SeqCst);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));

        let store = FileStore::open(&directory.0)?;
        let pending = store.get_estate(&id)?.unwrap();
        assert_eq!(pending.compensation.unwrap().refused_participant, 1);
        assert_eq!(pending.participants[2].phase, Phase::Aborted);
        let tail = pending.participants[2].run.as_deref().unwrap();
        assert_eq!(store.get(tail)?.unwrap().state, RunState::Stopped);
        assert_eq!(pending.participants[3].phase, Phase::Prepared);
        let dns_preparation = store
            .get(pending.participants[3].run.as_deref().unwrap())?
            .unwrap();
        assert_eq!(dns_preparation.state, RunState::Stopped);
        assert!(
            dns_preparation
                .locks
                .iter()
                .any(|lock| lock.state == bigip_execution::LockState::Held)
        );
        assert!(pending.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ratio(&ha.later.device), 2);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let pending = store.get_estate(&id)?.unwrap();
        assert_eq!(pending.participants[2].phase, Phase::Aborted);
        assert_eq!(pending.participants[3].phase, Phase::Prepared);
        assert!(pending.participants[0].revert.is_none());

        drop(reopened);
        ha.block_dns_cleanup.store(false, SeqCst);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let restoring = store.get_estate(&id)?.unwrap();
        for participant in &restoring.participants[2..] {
            assert_eq!(participant.phase, Phase::Aborted);
            assert_eq!(
                store
                    .get(participant.run.as_deref().unwrap())?
                    .unwrap()
                    .state,
                RunState::Stopped
            );
        }
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        ha.reverse_converged.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Partial);
        let settled = store.get_estate(&id)?.unwrap();
        assert_eq!(settled.participants[0].phase, Phase::Reverted);
        let reverse = settled.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(reverse.evidence.as_ref().unwrap().expected, revision(12));
        assert_eq!(ha.pushes.load(SeqCst), 2);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(all(fixture_deferred_inverse, not(fixture_independent_inverse))),
        ignore = "needs the deferred group inverse without the independent inverse"
    )]
    fn group_inverse_waits_if_an_independent_participant_already_switched() -> Result<(), Error> {
        use bigip_execution::{FileStore, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-held-consumer-{}",
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        let call = Call::new();
        let mut stage = stage();
        stage.devices.extend(["later".into(), "refusal".into()]);
        let mut tx = estate.transaction("revert-held-consumer", &stage);
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        ha.refusal.fault("PATCH", "/mgmt/tm/transaction/", false);
        let error = prepared.commit(&call).unwrap_err();
        assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
        assert_eq!(error.problem().code, "bigip.qualify.capability", "{error}");
        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let store = FileStore::open(&directory.0)?;
        let record = store.get_estate(&id)?.unwrap();
        assert_eq!(record.compensation.unwrap().refused_participant, 2);
        assert_eq!(record.participants[1].phase, Phase::Switched);
        assert_eq!(record.participants[2].phase, Phase::Refused);
        assert_eq!(record.participants[3].phase, Phase::Aborted);
        assert!(record.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ratio(&ha.later.device), 6);
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_deferred_inverse),
        ignore = "needs the deferred group inverse"
    )]
    fn grouped_revert_rechecks_a_satisfied_independent_participant_before_restoring_the_group()
    -> Result<(), Error> {
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-independent-noop-{}",
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        let call = Call::new();
        let mut stage = stage();
        stage.devices.extend(["later".into(), "refusal".into()]);
        let mut tx = estate.transaction("revert-independent-noop", &stage);
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        tx.edit_each(|authority, tx| {
            tx.edit(&pool(POOL), |pool| {
                pool.member(WEB1)
                    .set_ratio(if authority == "later" { 2 } else { 6 });
            });
        })?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        ha.refusal.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
        let store = FileStore::open(&directory.0)?;
        let pending = store.get_estate(&id)?.unwrap();
        let independent = &pending.participants[1];
        let source = store.get(independent.run.as_ref().unwrap())?.unwrap();
        assert_eq!(source.state, RunState::Satisfied);
        assert_eq!(independent.phase, Phase::Reverted);
        assert!(independent.revert.is_none());
        assert_eq!(ha.later.device.state().commits, 0);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        let change_independent_ratio = |ratio| {
            ha.later
                .device
                .state()
                .pools
                .get_mut(POOL)
                .unwrap()
                .members
                .get_mut(WEB1)
                .unwrap()
                .ratio = ratio;
        };
        change_independent_ratio(3);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let still_pending = store.get_estate(&id)?.unwrap();
        assert!(still_pending.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        change_independent_ratio(2);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        ha.reverse_converged.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Partial);
        let settled = store.get_estate(&id)?.unwrap();
        assert_eq!(settled.participants[1].phase, Phase::Reverted);
        assert!(settled.participants[1].revert.is_none());
        assert_eq!(ha.later.device.state().commits, 0);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_independent_inverse),
        ignore = "needs the independent inverse"
    )]
    fn grouped_revert_proves_a_lost_independent_inverse_before_restoring_the_group()
    -> Result<(), Error> {
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-independent-{}",
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        ha.later.lose_inverse_reply.store(true, SeqCst);
        let call = Call::new();
        let mut stage = stage();
        stage.devices.extend(["later".into(), "refusal".into()]);
        let mut tx = estate.transaction("revert-independent", &stage);
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        ha.refusal.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
        let store = FileStore::open(&directory.0)?;
        let pending = store.get_estate(&id)?.unwrap();
        let independent = &pending.participants[1];
        let inverse = independent.revert.as_deref().unwrap();
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::InDoubt);
        assert_eq!(independent.phase, Phase::Switched);
        assert!(bigip_execution::estate::check_reserved(&store, "later", None).is_err());
        assert!(pending.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.later.device), 2);
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ha.later.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 1);

        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::InDoubt);
        assert_eq!(ha.later.inverse_sends.load(SeqCst), 1);
        assert_eq!(ratio(&ha.writer), 6);

        ha.later.block_replies.store(false, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let verified = store.get_estate(&id)?.unwrap();
        assert_eq!(store.get(inverse)?.unwrap().state, RunState::Committed);
        assert_eq!(verified.participants[1].phase, Phase::Reverted);
        assert!(verified.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.writer), 6);

        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        ha.reverse_converged.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Partial);
        let settled = store.get_estate(&id)?.unwrap();
        assert_eq!(settled.participants[0].phase, Phase::Reverted);
        assert_eq!(settled.participants[1].phase, Phase::Reverted);
        assert!(bigip_execution::estate::check_reserved(&store, "later", None).is_ok());
        assert_eq!(ha.later.inverse_sends.load(SeqCst), 1);
        assert_eq!(ha.pushes.load(SeqCst), 2);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        not(fixture_independent_inverse),
        ignore = "needs the independent inverse"
    )]
    fn grouped_revert_reopens_multiple_independent_inverses_in_reverse_order() -> Result<(), Error>
    {
        use bigip_execution::{FileStore, RunState, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-grouped-revert-multiple-inverses-{}",
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.forward_ack.store(true, SeqCst);
        ha.successor.lose_inverse_reply.store(true, SeqCst);
        let call = Call::new();
        let mut stage = stage();
        stage
            .devices
            .extend(["later".into(), "successor".into(), "refusal".into()]);
        let mut tx = estate.transaction("revert-multiple-inverses", &stage);
        tx.policy(ReleasePolicy::Revert).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        ha.refusal.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
        let store = FileStore::open(&directory.0)?;
        let pending = store.get_estate(&id)?.unwrap();
        assert_eq!(pending.compensation.unwrap().refused_participant, 3);
        assert_eq!(pending.participants[3].phase, Phase::Refused);
        assert_eq!(pending.participants[4].phase, Phase::Aborted);
        let successor = &pending.participants[2];
        let successor_inverse = successor.revert.as_deref().unwrap();
        assert_eq!(successor.phase, Phase::Switched);
        assert_eq!(
            store.get(successor_inverse)?.unwrap().state,
            RunState::InDoubt
        );
        assert_eq!(pending.participants[1].phase, Phase::Switched);
        assert!(pending.participants[1].revert.is_none());
        assert!(pending.participants[0].revert.is_none());
        assert_eq!(ratio(&ha.successor.device), 2);
        assert_eq!(ratio(&ha.later.device), 6);
        assert_eq!(ratio(&ha.writer), 6);

        assert_eq!(inverse_sends(&ha), (1, 0, 0));
        assert_old_dns(&dns);
        drop(tx);
        drop(estate);

        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert_eq!(
            store.get(successor_inverse)?.unwrap().state,
            RunState::InDoubt
        );
        assert_eq!(inverse_sends(&ha), (1, 0, 0));
        ha.successor.block_replies.store(false, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        let verified = store.get_estate(&id)?.unwrap();
        assert_eq!(verified.participants[2].phase, Phase::Reverted);
        assert_eq!(
            verified.participants[2].revert.as_deref(),
            Some(successor_inverse)
        );
        assert_eq!(
            store.get(successor_inverse)?.unwrap().state,
            RunState::Committed
        );
        assert_eq!(inverse_sends(&ha), (1, 0, 0));
        drop(reopened);

        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        recover_earlier_inverse(&reopened, &store, &id, &ha, &dns, &call)?;
        drop(reopened);
        verify_reverse_readiness(&directory, &store, &id, &ha, &peer, &dns, &call)
    }

    fn inverse_sends(ha: &Ha) -> (u32, u32, u32) {
        (
            ha.successor.inverse_sends.load(SeqCst),
            ha.later.inverse_sends.load(SeqCst),
            ha.inverse_sends.load(SeqCst),
        )
    }

    fn assert_old_dns(dns: &Device) {
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        // Native preparation and cleanup may commit lock markers.
        assert!(
            dns.state()
                .log
                .iter()
                .all(|(method, path)| !path.starts_with("/mgmt/tm/gtm/") || method == "GET")
        );
    }

    fn recover_earlier_inverse(
        reopened: &Estate,
        store: &bigip_execution::FileStore,
        id: &str,
        ha: &Ha,
        dns: &Device,
        call: &Call,
    ) -> Result<(), Error> {
        use bigip_execution::{RunState, Store};

        let change_ratio = |device: &Device, ratio| {
            device
                .state()
                .pools
                .get_mut(POOL)
                .unwrap()
                .members
                .get_mut(WEB1)
                .unwrap()
                .ratio = ratio;
        };
        change_ratio(&ha.successor.device, 3);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        assert_eq!(inverse_sends(ha), (1, 0, 0));
        assert_eq!(ratio(&ha.later.device), 6);
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert_old_dns(dns);

        change_ratio(&ha.successor.device, 2);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        let verified = store.get_estate(id)?.unwrap();
        assert_eq!(verified.participants[1].phase, Phase::Reverted);
        let earlier_inverse = verified.participants[1].revert.as_deref().unwrap();
        assert_eq!(
            store.get(earlier_inverse)?.unwrap().state,
            RunState::Committed
        );
        assert!(verified.participants[0].revert.is_none());
        assert_eq!(inverse_sends(ha), (1, 1, 0));

        change_ratio(&ha.later.device, 3);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        assert_eq!(inverse_sends(ha), (1, 1, 0));
        assert_eq!(ratio(&ha.writer), 6);
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert_old_dns(dns);

        change_ratio(&ha.later.device, 2);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        let pending = store.get_estate(id)?.unwrap();
        let reverse = pending.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(reverse.before.expected, revision(11));
        assert_eq!(reverse.expected, Some(revision(12)));
        assert_eq!(ratio(&ha.writer), 2);
        assert_eq!(inverse_sends(ha), (1, 1, 1));
        assert_eq!(ha.pushes.load(SeqCst), 2);

        Ok(())
    }

    fn verify_reverse_readiness(
        directory: &Directory,
        store: &bigip_execution::FileStore,
        id: &str,
        ha: &Arc<Ha>,
        peer: &Device,
        dns: &Device,
        call: &Call,
    ) -> Result<(), Error> {
        use bigip_execution::Store;

        ha.active_b.store(true, SeqCst);
        ha.unready_b.store(true, SeqCst);
        ha.reverse_converged.store(true, SeqCst);
        let reopened = connect(&directory.0, ha, peer, dns)?;
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Decided);
        let pending = store.get_estate(id)?.unwrap();
        assert_eq!(pending.participants[0].phase, Phase::Switched);
        assert!(
            pending.participants[0]
                .revert_sync
                .as_ref()
                .unwrap()
                .serving
                .is_none()
        );
        assert_eq!(inverse_sends(ha), (1, 1, 1));
        assert_eq!(ha.pushes.load(SeqCst), 2);
        assert_old_dns(dns);

        ha.unready_b.store(false, SeqCst);
        assert_eq!(reopened.recover(call)?[0].state, EstateState::Partial);
        let settled = store.get_estate(id)?.unwrap();
        assert!(
            settled.participants[..3]
                .iter()
                .all(|p| p.phase == Phase::Reverted)
        );
        let reverse = settled.participants[0].revert_sync.as_ref().unwrap();
        assert_eq!(reverse.serving.as_deref(), Some("east-b"));
        let evidence = reverse.evidence.as_ref().unwrap();
        assert!(evidence.converged);
        assert_eq!(evidence.expected, revision(12));
        for (authority, local) in [("east-a", A), ("east-b", B)] {
            let status = &evidence.peers[authority];
            assert_eq!(status.local, local);
            assert_eq!(status.members[local], Some(revision(12)));
            assert!(bigip_execution::estate::check_reserved(store, authority, None).is_ok());
        }
        assert_eq!(inverse_sends(ha), (1, 1, 1));
        assert_eq!(ha.pushes.load(SeqCst), 2);
        assert_old_dns(dns);
        Ok(())
    }

    #[test]
    #[cfg_attr(not(fixture_config_sync), ignore = "needs the config sync push")]
    fn lost_group_push_and_disagreeing_failover_views_keep_dns_on_the_old_cohort()
    -> Result<(), Error> {
        recover_group_switch(ReleasePolicy::Hold, false)
    }

    #[test]
    #[cfg_attr(not(fixture_config_sync), ignore = "needs the config sync push")]
    fn a_retried_group_switch_still_requires_exact_peer_evidence_after_restart() -> Result<(), Error>
    {
        recover_group_switch(ReleasePolicy::Retry, false)
    }

    #[test]
    #[cfg_attr(
        not(all(fixture_config_sync, fixture_deferred_switch)),
        ignore = "needs the config sync push and the deferred group switch"
    )]
    fn deferred_group_retry_never_writes_prepare_markers_and_recovers_the_push() -> Result<(), Error>
    {
        recover_group_switch(ReleasePolicy::Retry, true)
    }

    #[test]
    #[cfg_attr(
        not(all(fixture_config_sync, fixture_deferred_switch)),
        ignore = "needs the config sync push and the deferred group switch"
    )]
    fn independent_adaptors_cannot_write_either_peer_of_a_deferred_group() -> Result<(), Error> {
        use bigip_execution::{FileStore, Store};

        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-group-independent-{}", std::process::id())),
        );
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        let independent = connect(&directory.0, &ha, &peer, &dns)?;
        let alias = open_writer_alias(&directory.0, &ha)?;
        let call = Call::new();
        let mut tx = estate.transaction("deferred-release", &stage());
        tx.policy(ReleasePolicy::Retry).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        let journal = FileStore::open(&directory.0)?;
        let record = journal.get_estate(&id)?.unwrap();
        let run = journal
            .get(record.participants[0].run.as_ref().unwrap())?
            .unwrap();
        assert_eq!(run.deferred_estate.as_deref(), Some(id.as_str()));
        assert_eq!((locks(&ha.writer), locks(&peer)), (0, 0));

        let mut competing_group = independent.transaction("other-group", &stage());
        competing_group.policy(ReleasePolicy::Retry).sync_group(
            "east-a",
            audit(),
            Some(FLOATING.into()),
            true,
        )?;
        set_ratio(&mut competing_group, 22)?;
        let before_group = ha.writer.state().log.len();
        let blocked = competing_group.prepare(&call).unwrap_err();
        assert_eq!(blocked.problem().code, "bigip.lock.held");
        assert_eq!(journal.estates()?.len(), 1);
        assert!(
            ha.writer.state().log[before_group..]
                .iter()
                .all(|(method, _)| method == "GET")
        );
        assert_independent_writers_blocked(&independent, &ha, &peer, "before-decision", &call)?;
        assert_alias_blocked(&alias, &ha, "before-decision", &call)?;

        let unknown = prepared.commit(&call).unwrap_err();
        assert!(matches!(unknown, Error::InDoubt(_)));
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert_independent_writers_blocked(&independent, &ha, &peer, "pending-push", &call)?;
        assert_alias_blocked(&alias, &ha, "pending-push", &call)?;
        assert_unrelated_group_writes(&directory.0, &call)?;
        assert_eq!((ratio(&ha.writer), ratio(&peer)), (6, 2));
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        Ok(())
    }

    /// A second host has a journal of its own, so it does not see the
    /// reservation of the first. The exact revision of the group stops it.
    #[test]
    #[cfg_attr(
        not(all(fixture_config_sync, fixture_deferred_switch)),
        ignore = "needs the config sync push and the deferred group switch"
    )]
    fn a_second_host_with_its_own_journal_never_writes_over_a_group_stage() -> Result<(), Error> {
        let directory = |host: &str| {
            Directory(
                std::env::temp_dir().join(format!("bigip-two-hosts-{host}-{}", std::process::id())),
            )
        };
        let (first, second) = (directory("first"), directory("second"));
        let (estate, ha, peer, dns) = lab(&first.0)?;
        let other = connect(&second.0, &ha, &peer, &dns)?;
        // Without a DNS switch: the lock of its wide IP would stop the second host.
        let estate = Estate::new(estate.adaptor().clone(), vec![]);
        let other = Estate::new(other.adaptor().clone(), vec![]);
        let call = Call::new();
        let begin = |estate: &Estate, name: &str, ratio: i64| {
            let mut tx = estate.transaction(name, &stage());
            tx.policy(ReleasePolicy::Retry).sync_group(
                "east-a",
                audit(),
                Some(FLOATING.into()),
                true,
            )?;
            set_ratio(&mut tx, ratio)?;
            tx.prepare(&call)
        };
        let ours = begin(&estate, "ours", 6)?;
        let theirs = begin(&other, "theirs", 22)?;

        ha.writer.fault("PATCH", "/mgmt/tm/transaction/", false);
        assert!(matches!(ours.commit(&call), Err(Error::InDoubt(_))));
        assert_eq!((ratio(&ha.writer), ha.pushes.load(SeqCst)), (6, 1));

        let sent = ha.writer.state().log.len();
        let refused = theirs.commit(&call).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.preview.changed");
        let late = begin(&other, "late", 22).map(|_| ()).unwrap_err();
        assert_eq!(late.problem().code, "bigip.preview.changed");
        assert_eq!(other.recover(&call)?, []);
        let log = ha.writer.state().log[sent..].to_vec();
        assert!(log.iter().all(|(method, _)| method == "GET"), "{log:?}");
        assert_eq!((ratio(&ha.writer), ha.pushes.load(SeqCst)), (6, 1));

        ha.converged.store(true, SeqCst);
        assert_eq!(estate.recover(&call)?[0].state, EstateState::Committed);
        assert_eq!((ratio(&ha.writer), ha.pushes.load(SeqCst)), (6, 1));
        Ok(())
    }

    struct OtherGroup(Arc<AtomicU32>);

    impl TmshCarrier for OtherGroup {
        fn protects_replies(&self) -> bool {
            true
        }

        fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
            match request.command.as_deref() {
                Some("show sys version") => {
                    return Ok(TmshReply {
                        stdout:
                            "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
                                .into(),
                        exit: Some(0),
                        ..TmshReply::default()
                    });
                }
                Some(command) if command.starts_with("run util bash") => {}
                _ => {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.connection.carrier",
                        "the fixture only carries group evidence",
                    ));
                }
            }
            self.0.fetch_add(1, SeqCst);
            let one = "/Common/other-one";
            let two = "/Common/other-two";
            let mut other_revision = revision(10);
            other_revision.originator = one.into();
            let report = json!({
                "devices": format!("cm device {one} {{\n self-device true\n}}\n"),
                "groups": format!("cm device-group {GROUP} {{\n auto-sync disabled\n full-load-on-sync false\n type sync-failover\n devices {{\n {one} {{ }}\n {two} {{ }}\n}}\n}}"),
                "rows": [
                    {"group": GROUP, "device": one, "revision": other_revision},
                    {"group": GROUP, "device": two, "revision": other_revision},
                ],
            });
            Ok(TmshReply {
                stdout: format!("{report}\n\n__bigip_shell_status=0\n"),
                exit: Some(0),
                ..TmshReply::default()
            })
        }
    }

    fn assert_unrelated_group_writes(journal: &std::path::Path, call: &Call) -> Result<(), Error> {
        let other = Device::with_pool(POOL, &[(WEB1, 2)]);
        let observations = Arc::new(AtomicU32::new(0));
        let drivers = Driver::from([
            RestDriver::new(Connection::exchange(other.clone())).into(),
            TmshDriver::new(Connection::tmsh(OtherGroup(Arc::clone(&observations)))).into(),
        ]);
        let adaptor =
            blocking::Adaptor::open([("different-peer", drivers)], Providers::journal(journal)?)?;
        let mut tx = adaptor
            .device("different-peer")?
            .transaction(Some("unrelated-write"));
        tx.edit(&pool(POOL), |pool| {
            pool.member(WEB1).set_ratio(22);
        });
        assert!(tx.commit(call)?.is_committed());
        assert!(observations.load(SeqCst) > 0);
        assert_eq!(ratio(&other), 22);
        Ok(())
    }

    fn open_writer_alias(
        journal: &std::path::Path,
        ha: &Arc<Ha>,
    ) -> Result<blocking::Adaptor, Error> {
        let drivers = Driver::from([
            RestDriver::new(Connection::exchange(ha.writer.clone())).into(),
            TmshDriver::new(Connection::tmsh(Peer {
                ha: Arc::clone(ha),
                local: A,
            }))
            .into(),
        ]);
        blocking::Adaptor::open([("writer-alias", drivers)], Providers::journal(journal)?)
    }

    fn assert_alias_blocked(
        alias: &blocking::Adaptor,
        ha: &Ha,
        stage: &str,
        call: &Call,
    ) -> Result<(), Error> {
        let before = ha.writer.state().log.len();
        let mut competing = alias.device("writer-alias")?.transaction(Some(stage));
        competing.edit(&pool(POOL), |pool| {
            pool.member(WEB1).set_ratio(22);
        });
        let error = competing.commit(call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.lock.held");
        assert_eq!(
            error.problem().native.device.as_deref(),
            Some("writer-alias")
        );
        assert!(
            ha.writer.state().log[before..]
                .iter()
                .all(|(method, _)| method == "GET")
        );
        Ok(())
    }

    fn assert_independent_writers_blocked(
        independent: &Estate,
        ha: &Ha,
        peer: &Device,
        stage: &str,
        call: &Call,
    ) -> Result<(), Error> {
        for (authority, device) in [("east-a", &ha.writer), ("east-b", peer)] {
            let before = device.state().log.len();
            let mut competing = independent
                .adaptor()
                .device(authority)?
                .transaction(Some(&format!("{stage}/{authority}")));
            competing.edit(&pool(POOL), |pool| {
                pool.member(WEB1).set_ratio(22);
            });
            assert_eq!(
                competing.commit(call).unwrap_err().problem().code,
                "bigip.lock.held"
            );
            assert!(
                device.state().log[before..]
                    .iter()
                    .all(|(method, _)| method == "GET")
            );
        }
        Ok(())
    }

    fn assert_group_reservation(estate: &Estate, peer: &Device, call: &Call) -> Result<(), Error> {
        let mut target = audit();
        target.expected = revision(11);
        let manual = bigip_control::baseline::ha::GroupSync {
            writer: "east-a".into(),
            previous: revision(10),
            target,
        };
        let blocked_push = estate
            .apply_config_sync(call, "competing-push", &manual, true)
            .unwrap_err();
        assert_eq!(blocked_push.problem().code, "bigip.lock.held");

        let mut competing = estate
            .adaptor()
            .device("east-b")?
            .transaction(Some("competing"));
        competing.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(22);
        });
        let before = peer.state().log.len();
        let blocked = competing.commit(call).unwrap_err();
        assert_eq!(blocked.problem().code, "bigip.lock.held");
        assert!(
            peer.state().log[before..]
                .iter()
                .all(|(method, _)| method == "GET")
        );

        Ok(())
    }

    fn recover_group_switch(policy: ReleasePolicy, deferred: bool) -> Result<(), Error> {
        use bigip_execution::{FileStore, Store};

        let directory = Directory(std::env::temp_dir().join(format!(
            "bigip-group-gate-{}-{deferred}-{}",
            policy.as_str(),
            std::process::id()
        )));
        let (estate, ha, peer, dns) = lab(&directory.0)?;
        ha.markers_advance_revision.store(deferred, SeqCst);
        let before_prepare = ha.writer.state().log.len();
        let call = Call::new();
        let mut tx = estate.transaction("release", &stage());
        tx.policy(policy)
            .sync_group("east-a", audit(), Some(FLOATING.into()), true)?;
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();
        if deferred {
            assert_eq!(locks(&ha.writer), 0);
            assert!(
                ha.writer.state().log[before_prepare..]
                    .iter()
                    .all(|(method, _)| method == "GET")
            );
        }

        assert_group_reservation(&estate, &peer, &call)?;
        if policy == ReleasePolicy::Retry {
            // The first switch is refused before reaching the fixture writer.
            ha.writer.fault("PATCH", "/mgmt/tm/transaction/", false);
        }
        let error = prepared.commit(&call).unwrap_err();
        let journal = FileStore::open(&directory.0)?;
        let record = journal.get_estate(&id)?.unwrap();
        let writer = &record.participants[0];
        if policy == ReleasePolicy::Retry {
            assert_eq!(writer.retries.len(), 1);
            let initial = journal.get(writer.run.as_ref().unwrap())?.unwrap();
            let replacement = journal.get(&writer.retries[0])?.unwrap();
            assert_ne!(initial.state, bigip_execution::RunState::Committed);
            assert_eq!(replacement.state, bigip_execution::RunState::Committed);
            assert_eq!(ratio(&ha.writer), 6);
            if deferred {
                assert_eq!(initial.deferred_estate.as_deref(), Some(id.as_str()));
                assert_eq!(replacement.deferred_estate.as_deref(), Some(id.as_str()));
                assert_eq!(replacement.locks.len(), 0);
                assert!(!ha.markers_changed_revision.load(SeqCst));
            }
        } else {
            assert_eq!(writer.retries.len(), 0);
        }
        assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        assert_eq!(
            estate
                .status(&id)?
                .sync_groups
                .values()
                .next()
                .unwrap()
                .expected,
            Some(revision(11))
        );
        drop(tx);
        drop(estate);
        let reopened = connect(&directory.0, &ha, &peer, &dns)?;
        ha.active_b.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        ha.converged.store(true, SeqCst);
        ha.split.store(true, SeqCst);
        assert_eq!(reopened.recover(&call)?[0].state, EstateState::Decided);
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));

        ha.split.store(false, SeqCst);
        let status = &reopened.recover(&call)?[0];
        assert_eq!(status.state, EstateState::Committed);
        assert!(
            status
                .participants
                .iter()
                .all(|(_, phase)| *phase == Phase::Switched)
        );
        let evidence = status.sync_groups.values().next().unwrap();
        assert_eq!(evidence.serving.as_deref(), Some("east-b"));
        assert!(evidence.evidence.as_ref().unwrap().converged);
        assert_eq!(ha.pushes.load(SeqCst), 1);
        assert!(!dns.gtm_pool_enabled(BLUE) && dns.gtm_pool_enabled(GREEN));
        Ok(())
    }
}
