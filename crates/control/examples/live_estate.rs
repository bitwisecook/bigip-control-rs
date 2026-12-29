// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Step 12g against two live lab devices: an estate transaction that
//! changes a pool on each device, with the switch of a wide IP on the first
//! device as the traffic commit point. A coordinator stops before the
//! decision, and one stops after it. Each coordinator is a child process.
//! After it stops, this process recovers the journal: without a decision
//! the recovery aborts every participant, and with one it completes every
//! switch, the traffic switch last. A last case commits, then reverts the
//! traffic switch.
//!
//! `BIGIP_SHELL_A` and `BIGIP_SHELL_B` are the commands that open a root
//! shell on each device. The first device needs the DNS module. The example
//! makes a test partition on each and deletes it, and never saves the
//! configuration. The DNS module saves its configuration by itself, so roll
//! the first device back to its snapshot after the run.
//!
//! ```text
//! BIGIP_SHELL_A='ssh lab1 bash -s' BIGIP_SHELL_B='ssh lab2 bash -s' \
//!     cargo run -p bigip-control --example live_estate -- JOURNAL
//! ```

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bigip_control::blocking::{Adaptor, Cohort, Estate, Providers, ServingPath, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, pool};
use serde_json::{Value as Json, json};
use support::{CurlExchange, Shell, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_estate_test";
const POOL: &str = "/bigip_estate_test/p";
const MEMBER: &str = "/bigip_estate_test/10.99.13.10:80";
const WIDE_IP: &str = "/bigip_estate_test/shop.estate-test.example";
const BLUE: &str = "/bigip_estate_test/blue";
const GREEN: &str = "/bigip_estate_test/green";
/// The address of each virtual server: device, cohort.
const ADDRESSES: [[&str; 2]; 2] = [
    ["10.99.13.20:80", "10.99.13.21:80"],
    ["10.99.13.30:80", "10.99.13.31:80"],
];

fn shells() -> [(&'static str, Shell); 2] {
    [
        ("lab1", Shell::from_var("BIGIP_SHELL_A")),
        ("lab2", Shell::from_var("BIGIP_SHELL_B")),
    ]
}

fn open(journal: &str) -> Estate {
    let drivers = shells().map(|(name, shell)| {
        (
            name,
            RestDriver::new(Connection::exchange(Arc::new(CurlExchange::new(shell)))),
        )
    });
    let adaptor =
        Adaptor::open(drivers, Providers::journal(journal).expect("journal")).expect("adaptor");
    let cohort = |pool: &str, virtual_server: &str| Cohort {
        pool: pool.into(),
        listeners: vec![
            ("lab1".into(), virtual_server.into()),
            ("lab2".into(), virtual_server.into()),
        ],
    };
    Estate::new(adaptor, vec![]).serving(vec![ServingPath {
        name: "shop".into(),
        dns: "lab1".into(),
        wide_ip: WIDE_IP.into(),
        cohorts: [
            cohort(BLUE, "/bigip_estate_test/vs_blue"),
            cohort(GREEN, "/bigip_estate_test/vs_green"),
        ],
    }])
}

fn stage() -> Stage {
    Stage {
        name: "all".into(),
        devices: vec!["lab1".into(), "lab2".into()],
    }
}

fn setup(shell: &Shell, index: usize) -> String {
    let [blue, green] = ADDRESSES[index];
    let mut script = format!(
        "create auth partition {PARTITION}
cd /{PARTITION}
create ltm pool p members add {{ 10.99.13.10:80 {{ ratio 1 }} }}
create ltm virtual vs_blue destination {blue} pool p
create ltm virtual vs_green destination {green} pool p"
    );
    if index == 0 {
        // The DNS module: one generic server with the virtual servers of
        // both devices, a pool for each cohort, and the wide IP. Blue
        // serves.
        let servers: Vec<String> = ADDRESSES
            .iter()
            .enumerate()
            .flat_map(|(device, [b, g])| {
                [
                    format!("blue{device} {{ destination {b} }}"),
                    format!("green{device} {{ destination {g} }}"),
                ]
            })
            .collect();
        let _ = write!(
            script,
            "
create gtm datacenter /Common/bigip_estate_test_dc
create gtm server /Common/bigip_estate_test_srv datacenter /Common/bigip_estate_test_dc product generic-host addresses add {{ 10.99.13.1 {{ }} }} virtual-servers add {{ {} }}
create gtm pool a {BLUE} members add {{ /Common/bigip_estate_test_srv:blue0 {{ }} /Common/bigip_estate_test_srv:blue1 {{ }} }}
create gtm pool a {GREEN} members add {{ /Common/bigip_estate_test_srv:green0 {{ }} /Common/bigip_estate_test_srv:green1 {{ }} }} disabled
create gtm wideip a {WIDE_IP} pool-lb-mode global-availability pools add {{ {BLUE} {{ order 0 }} {GREEN} {{ order 1 }} }}",
            servers.join(" ")
        );
    }
    let (out, err) = tmsh(shell, &script);
    format!("{out}{err}").trim().to_owned()
}

fn teardown(shell: &Shell) -> Json {
    let (groups, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm data-group internal one-line"),
    );
    let mut deleted = 0;
    for line in groups.lines() {
        if let Some(name) = line.split_whitespace().nth(3) {
            tmsh(
                shell,
                &format!("delete ltm data-group internal /{PARTITION}/{name}"),
            );
            deleted += 1;
        }
    }
    let (out, err) = tmsh(
        shell,
        &format!(
            "delete gtm wideip a {WIDE_IP}
delete gtm pool a {BLUE} {GREEN}
delete gtm server /Common/bigip_estate_test_srv
delete gtm datacenter /Common/bigip_estate_test_dc
cd /{PARTITION}
delete ltm virtual vs_blue vs_green
delete ltm pool p
delete ltm node 10.99.13.10
delete ltm virtual-address {}
cd /Common
delete auth partition {PARTITION}",
            ADDRESSES
                .iter()
                .flatten()
                .map(|a| a.split(':').next().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" ")
        ),
    );
    json!({"data_groups": deleted, "tmsh": format!("{out}{err}").trim()})
}

/// The ratio of the member, and the names of the data groups of locks.
fn state(shell: &Shell) -> Json {
    let (pool, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm pool p members {{ 10.99.13.10:80 {{ ratio }} }}"),
    );
    let ratio = pool
        .split_whitespace()
        .skip_while(|w| *w != "ratio")
        .nth(1)
        .and_then(|r| r.parse::<i64>().ok());
    let (groups, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm data-group internal one-line"),
    );
    let mut kinds: Vec<&str> = groups
        .lines()
        .filter_map(|l| l.split_whitespace().nth(3))
        .map(|name| {
            ["bigip_lock_", "bigip_held_", "bigip_fence_"]
                .into_iter()
                .find(|p| name.starts_with(p))
                .unwrap_or("other")
        })
        .collect();
    kinds.sort_unstable();
    let (pools, _) = tmsh(shell, &format!("list gtm pool a {BLUE} {GREEN} one-line"));
    let serving: Vec<&str> = pools
        .lines()
        .filter(|l| !l.contains(" disabled "))
        .filter_map(|l| l.split_whitespace().nth(3))
        .collect();
    json!({"ratio": ratio, "data_groups": kinds, "dns_enabled": serving})
}

fn states() -> Json {
    let out: serde_json::Map<String, Json> = shells()
        .into_iter()
        .map(|(name, shell)| (name.to_owned(), state(&shell)))
        .collect();
    Json::Object(out)
}

/// A coordinator in a child process: it prepares a release, then stops
/// before the decision, or just after the journal records it.
fn coordinator(journal: &str, release: &str, ratio: i64, after_decision: bool) {
    let estate = open(journal);
    let call = Call::new();
    let mut tx = estate.transaction(release, &stage());
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(MEMBER).set_ratio(ratio);
        });
    })
    .expect("edit");
    let prepared = match tx.prepare(&call) {
        Ok(prepared) => prepared,
        Err(error) => {
            record("child-prepare", error_json(&error));
            std::process::exit(2);
        }
    };
    let id = prepared.id().to_owned();
    record(
        "child-prepared",
        json!({"id": id, "status": format!("{:?}", prepared.status())}),
    );
    if !after_decision {
        // The coordinator stops before the decision: no handle is dropped,
        // no lock is given up.
        std::process::exit(0);
    }
    let file = Path::new(journal)
        .join("estates")
        .join(format!("{id}.json"));
    std::thread::spawn(move || {
        loop {
            let decided = std::fs::read(&file)
                .ok()
                .and_then(|b| serde_json::from_slice::<Json>(&b).ok())
                .is_some_and(|r| r["decision"].is_u64());
            if decided {
                // The coordinator stops just after the commit point.
                std::process::exit(0);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let outcome = prepared.commit(&call);
    record(
        "child-commit",
        json!({"finished": outcome.map_or_else(|e| error_json(&e), |o| json!(o.len()))}),
    );
}

fn child(journal: &str, release: &str, ratio: i64, after_decision: bool) -> Json {
    let exe = std::env::current_exe().expect("exe");
    let mode = if after_decision { "after" } else { "before" };
    let output = std::process::Command::new(exe)
        .args([journal, "--child", mode, release, &ratio.to_string()])
        .output()
        .expect("child");
    json!({"exit": output.status.code(),
           "stdout": String::from_utf8_lossy(&output.stdout).lines().collect::<Vec<_>>(),
           "stderr": String::from_utf8_lossy(&output.stderr).trim()})
}

fn case(journal: &str, release: &str, ratio: i64, after_decision: bool) {
    let child = child(journal, release, ratio, after_decision);
    let stopped = states();
    let estate = open(journal);
    let call = Call::new();
    let recovered: Vec<Json> = estate.recover(&call).map_or_else(
        |e| vec![error_json(&e)],
        |all| {
            all.iter()
                .map(|s| {
                    json!({"id": s.id, "state": s.state.as_str(), "epoch": s.epoch,
                           "decided": s.decided,
                           "participants": s.participants.iter()
                               .map(|(a, p)| json!([a, p.as_str()])).collect::<Vec<_>>(),
                           "first_failure": s.first_failure})
                })
                .collect()
        },
    );
    record(
        release,
        json!({"child": child, "stopped": stopped, "recovered": recovered, "after": states()}),
    );
}

/// A full commit, then the revert of the traffic switch alone.
fn commit_and_revert(journal: &str, release: &str, ratio: i64) {
    let estate = open(journal);
    let call = Call::new();
    let mut tx = estate.transaction(release, &stage());
    let plans: Vec<Json> = tx.cohorts(&call).map_or_else(
        |e| vec![error_json(&e)],
        |plans| {
            plans
                .iter()
                .map(|p| json!({"path": p.path, "live": p.live.pool, "idle": p.idle.pool}))
                .collect()
        },
    );
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(MEMBER).set_ratio(ratio);
        });
    })
    .expect("edit");
    let committed = tx.commit(&call);
    let labels: Vec<String> = committed.as_ref().map_or_else(
        |_| Vec::new(),
        |o| o.iter().map(|(l, _)| l.clone()).collect(),
    );
    let after = states();
    let reverted = committed.as_ref().ok().and_then(|outcomes| {
        outcomes
            .iter()
            .find(|(label, _)| label.starts_with("traffic:"))
            .map(|(_, o)| o.revert(&call).map(|r| r.is_committed()))
    });
    record(
        release,
        json!({
            "guarantee": tx.guarantee().as_str(),
            "plans": plans,
            "committed": committed.as_ref().err().map(error_json),
            "participants": labels,
            "after": after,
            "traffic_reverted": reverted.map(|r| r.map_err(|e| error_json(&e))),
            "after_revert": states(),
        }),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let journal = args.get(1).expect("a journal directory").clone();
    if args.get(2).map(String::as_str) == Some("--child") {
        let ratio = args[5].parse().expect("ratio");
        coordinator(&journal, &args[4], ratio, args[3] == "after");
        return;
    }
    for (index, (name, shell)) in shells().into_iter().enumerate() {
        record(&format!("config-before-{name}"), json!(digest(&shell)));
        record(&format!("teardown-{name}"), teardown(&shell));
        record(&format!("setup-{name}"), json!(setup(&shell, index)));
    }
    record("start", states());
    let stamp = std::process::id();
    case(&journal, &format!("before-{stamp}"), 5, false);
    case(&journal, &format!("after-{stamp}"), 7, true);
    commit_and_revert(&journal, &format!("commit-{stamp}"), 9);
    for (name, shell) in shells() {
        record(&format!("teardown-{name}"), teardown(&shell));
        record(&format!("config-after-{name}"), json!(digest(&shell)));
    }
}
