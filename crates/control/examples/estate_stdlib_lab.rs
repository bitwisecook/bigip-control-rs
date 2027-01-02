// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Estate lab qualification. The default action reads both physical members.
//! Each configured command opens the approved appliance shell through SSH with
//! independently pinned host keys. Provisioning is explicit and journalled.

mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read as _,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bigip_control::baseline::{
    device_groups::{EnsureGroup, GroupKind, GroupStep},
    failover::FailoverStep,
    ha::{Delta, GroupAudit, GroupSync, TrafficStatus},
    trust::{AddPeer, Authority},
};
use bigip_control::blocking::{Adaptor, Device, Driver, Estate, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Limits, parse_format};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::estate::definitions::Digest;
use bigip_control::secret::{SecretValue, SuppliedSecrets};
use bigip_control::transport::{Connection, TmshCarrier, TmshReply, TmshRequest};
use bigip_control::{Call, Class, Delivery, Problem, Read, Value};
use bigip_object::ObjectRef;
use bigip_secrets::zeroize::Zeroizing;
use serde_json::json;
use support::{Shell, ShellTmsh};

struct ProtectedRead(ShellTmsh);

const HA_READ_COMMAND: &str = "0b0b09dfccdd6c8b0c3c9293b49159a7b0ab264fd463e570d160537f98163dcb";

fn is_ha_read(command: &str) -> bool {
    Digest::of("estate.lab-read-command", &command)
        .is_ok_and(|digest| digest.to_string() == HA_READ_COMMAND)
}

impl TmshCarrier for ProtectedRead {
    fn protects_replies(&self) -> bool {
        // This harness accepts only an authenticated SSH test route. The
        // operator must pin the appliance and jump host before invoking it.
        true
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let allowed = request
            .command
            .as_ref()
            .is_some_and(|command| command == "show sys version" || is_ha_read(command));
        if request.input.is_some() || !allowed {
            return Err(Problem::new(
                Class::Denied,
                "bigip.qualify.read-only",
                "the estate lab reader only permits native inventory evidence",
            ));
        }
        self.0.run(call, request)
    }
}

struct ProtectedAdmin {
    shell: Shell,
    nonsecret: ShellTmsh,
    fault: SyncFault,
    lost: AtomicBool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SyncFault {
    None,
    LoseReply,
    InspectOnly,
}

impl ProtectedAdmin {
    fn new(shell: Shell, fault: SyncFault) -> Self {
        let nonsecret = ShellTmsh::new(shell.clone());
        Self {
            shell,
            nonsecret,
            fault,
            lost: AtomicBool::new(false),
        }
    }

    fn nonsecret(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let sync = [PROOF_GROUP, GROUP].into_iter().any(|group| {
            request.command.as_deref()
                == Some(
                    format!(
                        "run /cm config-sync to-group {}",
                        bigip_conf_tree::objects::quote(group)
                    )
                    .as_str(),
                )
        });
        let lost = self.lost.load(Ordering::SeqCst);
        if sync && (lost || self.fault == SyncFault::InspectOnly) {
            return Err(Problem::new(
                Class::Denied,
                "bigip.qualify.read-only",
                "the lab recovery carrier allows inspection only",
            ));
        }
        if lost && request.command.as_deref().is_some_and(is_ha_read) {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the lab carrier lost contact after the push",
            ));
        }
        let reply = self.nonsecret.run(call, request)?;
        if sync
            && self.fault == SyncFault::LoseReply
            && reply.exit == Some(0)
            && reply.stdout.trim().is_empty()
        {
            self.lost.store(true, Ordering::SeqCst);
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the lab carrier discarded the acknowledged push reply",
            )
            .delivered(Delivery::MaybeDelivered));
        }
        Ok(reply)
    }
}

impl TmshCarrier for ProtectedAdmin {
    fn protects_replies(&self) -> bool {
        true
    }
    fn protects_input(&self) -> bool {
        true
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        if !request.secret {
            return self.nonsecret(call, request);
        }
        let input = request
            .input
            .as_ref()
            .filter(|input| {
                request.command.is_none() && !input.lines().any(|line| line == "SDK_LAB_TMSH_STDIN")
            })
            .ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.preview.requirements",
                    "the secret lab step requires tmsh standard input",
                )
            })?;
        let script = Zeroizing::new(format!(
            "tmsh -q <<'SDK_LAB_TMSH_STDIN'\n{input}\nSDK_LAB_TMSH_STDIN\n"
        ));
        let (stdout, stderr, exit) = self.shell.run(&script).map_err(|error| {
            Problem::new(
                Class::Unavailable,
                "bigip.transport.shell",
                error.to_string(),
            )
        })?;
        Ok(TmshReply {
            stdout,
            stderr,
            exit: Some(exit),
        })
    }
}

const ROUTES: [(&str, &str); 2] = [("a", "BIGIP_SHELL_A"), ("b", "BIGIP_SHELL_B")];
const GROUP: &str = "/Common/control-ha";
const PROOF_GROUP: &str = "/Common/estate-stdlib-delta-proof";
const TRAFFIC_GROUP: &str = "/Common/traffic-group-1";

fn enroll(
    call: &Call,
    initiator: &Device,
    vault: &SuppliedSecrets,
    peer: &str,
    name: String,
    [address, fingerprint, username]: [&str; 3],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut password = Vec::new();
    std::io::stdin().read_to_end(&mut password)?;
    if password.is_empty() {
        return Err(
            "the lab trust action requires an administrator credential on standard input".into(),
        );
    }
    let token = vault.supply(SecretValue::from(password), "lab-admin")?;
    let intent = AddPeer {
        name,
        address: address.into(),
        authority: Authority::Certificate,
        sha1_fingerprint: fingerprint.into(),
        username: username.into(),
        password: token,
    };
    let request = format!("estate-stdlib-lab-trust-{peer}");
    let mut transaction = initiator.ensure_trusted_peer(&intent, Some(&request))?;
    // The explicit trust action is reserved for the two snapshotted lab guests.
    transaction.accept_irreversible();
    if !transaction.qualify(call)?.is_ready() {
        return Err("the exact lab trust preview has blockers".into());
    }
    let outcome = transaction.commit(call)?;
    println!(
        "{}",
        json!({"trustCommitted": outcome.is_committed(), "peer": intent.name})
    );
    Ok(())
}

fn ensure_group(
    call: &Call,
    writer: &Device,
    members: BTreeSet<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let intent = GroupStep::Ensure(EnsureGroup {
        name: GROUP.into(),
        kind: GroupKind::SyncFailover,
        members,
        auto_sync: Some(false),
        full_load_on_sync: Some(false),
        network_failover: Some(true),
    });
    let mut transaction =
        writer.change_device_group(&intent, Some("estate-stdlib-lab-ha-group"))?;
    // Both trust domains were just checked against the exact lab pair.
    transaction.accept_irreversible();
    if !transaction.qualify(call)?.is_ready() {
        return Err("the exact lab group preview has blockers".into());
    }
    let outcome = transaction.commit(call)?;
    println!(
        "{}",
        json!({"groupCommitted": outcome.is_committed(), "group": GROUP})
    );
    Ok(())
}

fn sync_lab(
    call: &Call,
    adaptor: Adaptor,
    peers: &BTreeMap<String, String>,
    request: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let intent: GroupSync = serde_json::from_reader(std::io::stdin().lock())?;
    assert_eq!(intent.writer, "a");
    assert!(matches!(intent.target.group.as_str(), GROUP | PROOF_GROUP));
    assert_eq!(&intent.target.peers, peers);
    let estate = Estate::new(adaptor, vec![]);
    if let Some(request) = request {
        // The lab trace covers the whole group, including the receiving save.
        let outcome = estate.apply_config_sync(call, request, &intent, true)?;
        println!("{}", serde_json::to_string(&outcome)?);
    } else {
        let cache = estate.preview_config_sync_cache(call, &intent)?;
        println!("{}", serde_json::to_string(&cache)?);
    }
    Ok(())
}

fn reviewed_sync_lab(
    call: &Call,
    adaptor: Adaptor,
    peers: &BTreeMap<String, String>,
    request: &str,
    fault: SyncFault,
) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(serde::Deserialize)]
    struct Reviewed {
        intent: GroupSync,
        delta: Delta,
    }
    let reviewed: Reviewed = serde_json::from_reader(std::io::stdin().lock())?;
    assert_eq!(reviewed.intent.writer, "a");
    assert!(
        reviewed.intent.target.group == PROOF_GROUP
            || (fault != SyncFault::LoseReply && reviewed.intent.target.group == GROUP)
    );
    assert_eq!(&reviewed.intent.target.peers, peers);
    let estate = Estate::new(adaptor, vec![]);
    let outcome = if fault == SyncFault::InspectOnly {
        estate
            .inspect_reviewed_config_sync(call, request, &reviewed.intent, &reviewed.delta)?
            .ok_or("the exact ConfigSync attempt is not in the journal")?
    } else {
        estate.apply_reviewed_config_sync(call, request, &reviewed.intent, &reviewed.delta)?
    };
    println!("{}", serde_json::to_string(&outcome)?);
    Ok(())
}

fn failover_lab(
    call: &Call,
    [(a, a_name), (b, b_name)]: [(&Device, &str); 2],
    target: &str,
    request: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let (source, source_name, target_name) = match target {
        "a" => (b, b_name, a_name),
        "b" => (a, a_name, b_name),
        _ => return Err("the failover target must be a or b".into()),
    };
    let members = BTreeSet::from([a_name, b_name]);
    let status = || -> Result<TrafficStatus, Box<dyn std::error::Error>> {
        let mut left = a.failover_state(call)?;
        let right = b.failover_state(call)?;
        let observed = left
            .traffic_groups
            .remove(TRAFFIC_GROUP)
            .ok_or("lab traffic group is absent")?;
        if left.local != a_name
            || right.local != b_name
            || observed
                .keys()
                .map(String::as_str)
                .ne(members.iter().copied())
            || right.traffic_groups.get(TRAFFIC_GROUP) != Some(&observed)
        {
            return Err("lab traffic group views disagree".into());
        }
        Ok(TrafficStatus {
            group: TRAFFIC_GROUP.into(),
            members: observed,
        })
    };
    assert_eq!(status()?.active(), Some(source_name));
    let intent = FailoverStep::Standby {
        traffic_group: TRAFFIC_GROUP.into(),
        device: target_name.into(),
    };
    let mut transaction = source.change_failover(&intent, Some(request))?;
    transaction.accept_irreversible();
    if !transaction.qualify(call)?.is_ready() {
        return Err("the scoped lab failover preview has blockers".into());
    }
    let outcome = transaction.commit(call)?;
    let observed = status()?;
    assert_eq!(observed.active(), Some(target_name));
    println!(
        "{}",
        json!({"failoverCommitted": outcome.is_committed(), "traffic": observed})
    );
    Ok(())
}

fn provision(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::var("BIGIP_LAB_JOURNAL")?;
    let vault = Arc::new(SuppliedSecrets::new());
    let fault = match args.first().map(String::as_str) {
        Some("reviewed-sync-drop-reply") => SyncFault::LoseReply,
        Some("reviewed-sync-inspect") => SyncFault::InspectOnly,
        _ => SyncFault::None,
    };
    let adaptor = Adaptor::open(
        ROUTES.map(|(name, route)| {
            let fault = if name == "a" { fault } else { SyncFault::None };
            (
                name,
                TmshDriver::new(Connection::tmsh(ProtectedAdmin::new(
                    Shell::from_var(route),
                    fault,
                ))),
            )
        }),
        Providers::journal(directory)?.secrets(vault.clone()),
    )?;
    let call = Call::new();
    let a = adaptor.device("a")?;
    let b = adaptor.device("b")?;
    let a_before = a.trust_domain(&call)?;
    let b_before = b.trust_domain(&call)?;
    let members = BTreeSet::from([a_before.local.clone(), b_before.local.clone()]);
    assert_eq!(members.len(), 2);
    for observed in [&a_before, &b_before] {
        assert!(
            observed
                .devices
                .keys()
                .all(|member| members.contains(member)),
            "unexpected appliance in the lab trust domain"
        );
    }
    match args {
        [mode, peer, address, fingerprint, username] if mode == "trust" => {
            let (initiator, target) = match peer.as_str() {
                "a" => (&b, a_before),
                "b" => (&a, b_before),
                _ => return Err("the trust peer must be a or b".into()),
            };
            assert_eq!(
                target.devices.get(&target.local).and_then(Option::as_ref),
                Some(address)
            );
            enroll(
                &call,
                initiator,
                &vault,
                peer,
                target.local,
                [address, fingerprint, username],
            )
        }
        [mode] if mode == "group" => {
            for observed in [&a_before, &b_before] {
                assert!(observed.devices.keys().eq(members.iter()));
            }
            ensure_group(&call, &a, members)
        }
        [mode, tail @ ..] if matches!(mode.as_str(), "sync" | "cache") => {
            let request = match (mode.as_str(), tail) {
                ("sync", [request]) => Some(request.as_str()),
                ("cache", []) => None,
                _ => return Err("expected sync REQUEST or cache".into()),
            };
            sync_lab(
                &call,
                adaptor,
                &BTreeMap::from([("a".into(), a_before.local), ("b".into(), b_before.local)]),
                request,
            )
        }
        [mode, request] if matches!(mode.as_str(), "reviewed-sync" | "reviewed-sync-drop-reply" | "reviewed-sync-inspect") => reviewed_sync_lab(
            &call,
            adaptor,
            &BTreeMap::from([("a".into(), a_before.local), ("b".into(), b_before.local)]),
            request,
            fault,
        ),
        [mode, target, request] if mode == "failover" => failover_lab(
            &call,
            [(&a, &a_before.local), (&b, &b_before.local)],
            target,
            request,
        ),
        _ => Err(
            "expected trust PEER ADDRESS SHA1 USER, group, cache, sync REQUEST, reviewed-sync REQUEST or failover TARGET REQUEST"
                .into(),
        ),
    }
}

fn inspect_archive(
    format: &str,
    path: &str,
    expanded: Option<u64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut limits = Limits::default();
    if let Some(expanded) = expanded {
        limits.expanded = expanded;
    }
    let driver = ArchiveDriver::new(Connection::file(path)).with_limits(limits);
    let driver = Driver::archive(&driver, Some(parse_format(format)?), None);
    let adaptor = Adaptor::open([("capture", driver)], Providers::in_memory())?;
    let fixture = [
        ("virtual", "ltm/virtual", "/EstateStdlibLab/shop_virtual"),
        ("pool", "ltm/pool", "/EstateStdlibLab/shop_pool"),
        (
            "monitor",
            "ltm/monitor/http",
            "/EstateStdlibLab/shop_health",
        ),
        ("tls", "ltm/profile/client-ssl", "/EstateStdlibLab/shop_tls"),
        (
            "firewall",
            "security/firewall/policy",
            "/EstateStdlibLab/shop_firewall",
        ),
        ("waf", "asm/policy", "/EstateStdlibLab/shop_waf"),
        (
            "access",
            "apm/profile/access",
            "/EstateStdlibLab/shop_access",
        ),
        ("dns", "gtm/wideip/a", "/Common/estate-stdlib-shop.lab.test"),
    ];
    let keys = fixture.map(|(label, kind, name)| (label, ObjectRef::new(kind, name)));
    let read = Read::keys(keys.iter().map(|(_, key)| key.clone()));
    let view = adaptor.device("capture")?.load(&Call::new(), read)?;
    let listener_disabled = view.observation(&keys[0].1).and_then(|item| {
        item.field("enabled")
            .value()
            .map(|enabled| enabled == &Value::Flag(false))
    });
    let loaded: BTreeMap<_, _> = keys
        .into_iter()
        .map(|(label, key)| (label, view.observation(&key).is_some()))
        .collect();
    println!(
        "{}",
        json!({"loaded": loaded, "listenerDisabled": listener_disabled})
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [mode, format, path] if mode == "archive" => return inspect_archive(format, path, None),
        [mode, format, path, expanded] if mode == "archive" => {
            return inspect_archive(format, path, Some(expanded.parse()?));
        }
        _ => {}
    }
    let proof_audit = matches!(args.as_slice(), [mode] if mode == "audit-proof");
    if !args.is_empty() && !proof_audit {
        return provision(&args);
    }
    let drivers = ROUTES.map(|(name, route)| {
        (
            name,
            TmshDriver::new(Connection::tmsh(ProtectedRead(ShellTmsh::new(
                Shell::from_var(route),
            )))),
        )
    });
    let adaptor = Adaptor::open(drivers, Providers::in_memory())?;
    let call = Call::new();
    let group = if proof_audit { PROOF_GROUP } else { GROUP };
    let observed = ROUTES
        .into_iter()
        .map(|(name, _)| Ok((name, adaptor.device(name)?.config_sync_group(&call, group)?)))
        .collect::<Result<BTreeMap<_, _>, bigip_control::Error>>()?;
    let names = observed
        .values()
        .map(|status| status.local.as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        names.len(),
        2,
        "each read must identify a distinct physical peer"
    );
    let members_match = observed.values().all(|status| {
        status
            .members
            .keys()
            .map(String::as_str)
            .eq(names.iter().copied())
    });
    let writer = &observed["a"];
    let revision = writer.members.get(&writer.local).cloned().flatten();
    let comparison = revision
        .map(|expected| {
            GroupAudit {
                group: group.into(),
                peers: observed
                    .iter()
                    .map(|(name, status)| ((*name).into(), status.local.clone()))
                    .collect(),
                expected,
            }
            .inspect(|name, _| Ok::<_, Problem>(observed[name].clone()))
        })
        .transpose()?;
    assert!(!comparison.as_ref().is_some_and(|result| result.converged) || members_match);
    println!(
        "{}",
        json!({
            "group": group,
            "peerMembers": observed.iter().map(|(name, status)| (*name, status.members.keys().collect::<Vec<_>>())).collect::<BTreeMap<_, _>>(),
            "expectedMembersPresent": members_match,
            "revisionCompared": comparison.is_some(),
            "converged": comparison.is_some_and(|result| result.converged),
        })
    );
    Ok(())
}
