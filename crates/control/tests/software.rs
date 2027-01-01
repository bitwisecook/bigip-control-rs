// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod kept;
mod unproven;

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const IMAGE: &str = "BIGIP-21.1.0.4.0.0.3.iso";
const MEMBER: &str = "02:00:00:00:00:01";
const OTHER_MEMBER: &str = "02:00:00:00:00:02";
const SHA256: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const COMMAND: &str = "install /sys software image BIGIP-21.1.0.4.0.0.3.iso volume HD1.2";
const ACTIVE: &str = "sys software status HD1.1 {\n active yes\n build 0.0.3\n product BIG-IP\n status complete\n version 21.1.0.4\n volume HD1.1\n}\n";
const EMPTY: &str = "sys software status HD1.2 {\n active no\n build none\n product none\n status complete\n version none\n volume HD1.2\n}\n";
const INSTALLED: &str = "sys software status HD1.2 {\n active no\n build 0.0.3\n product BIG-IP\n status complete\n version 21.1.0.4\n volume HD1.2\n}\n";

#[derive(Clone, Copy)]
enum Reply {
    Acknowledge,
    Lose,
}

struct Fixture {
    state: AtomicU8,
    sends: AtomicU8,
    reply: Reply,
    digest: Mutex<&'static str>,
    /// The build that `show sys version` gives, or `None` if it fails.
    build: Mutex<Option<&'static str>>,
    member: Mutex<&'static str>,
    volume_reads: AtomicU8,
    receipt: Mutex<Option<Receipt>>,
    /// The status that the volume shows in each read after the command. The
    /// last one stays.
    statuses: Mutex<Vec<&'static str>>,
}

impl Fixture {
    fn new(reply: Reply) -> Arc<Self> {
        Arc::new(Self {
            state: AtomicU8::new(0),
            sends: AtomicU8::new(0),
            reply,
            digest: Mutex::new(SHA256),
            build: Mutex::new(Some("0.0.3")),
            member: Mutex::new(MEMBER),
            volume_reads: AtomicU8::new(0),
            receipt: Mutex::new(None),
            statuses: Mutex::new(vec!["installing 10.000 pct"]),
        })
    }
}

impl Recorder for Fixture {
    fn receipt(&self, _attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        *self.receipt.lock().unwrap() = Some(receipt.clone());
        Ok(())
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none());
        let stdout = match request.command.as_deref() {
            Some("show sys version") => {
                let Some(build) = *self.build.lock().unwrap() else {
                    return Err(Problem::new(
                        Class::Unavailable,
                        "fixture.version",
                        "no reply",
                    ));
                };
                format!("Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    {build}\n")
            }
            Some("list /sys software image") => format!(
                "sys software image {IMAGE} {{\n build 0.0.3\n product BIG-IP\n version 21.1.0.4\n verified yes\n}}\n"
            ),
            Some("list /cm device recursive self-device base-mac") => format!(
                "cm device /Common/edge {{\n self-device true\n base-mac {}\n}}\n",
                *self.member.lock().unwrap()
            ),
            Some("show /sys software status field-fmt") => {
                self.volume_reads.fetch_add(1, SeqCst);
                match self.state.load(SeqCst) {
                    0 => format!("{ACTIVE}{EMPTY}"),
                    1 => {
                        let mut statuses = self.statuses.lock().unwrap();
                        let status = if statuses.len() > 1 {
                            statuses.remove(0)
                        } else {
                            statuses[0]
                        };
                        let volume = if status == "not started" {
                            EMPTY.to_owned()
                        } else {
                            INSTALLED.replace("status complete", &format!("status {status}"))
                        };
                        format!("{ACTIVE}{volume}")
                    }
                    2 => format!("{ACTIVE}{INSTALLED}"),
                    3 => format!("{ACTIVE}{}", EMPTY.replace("active no", "active yes")),
                    4 => ACTIVE.into(),
                    _ => panic!("unexpected fixture state"),
                }
            }
            Some(COMMAND) => {
                let recorded = self.receipt.lock().unwrap();
                let Some(Receipt::SoftwareInstall {
                    device: Some(device),
                    acknowledged: false,
                }) = recorded.as_ref()
                else {
                    panic!("expected a device-bound receipt before sending");
                };
                assert_eq!(device.member, format!("baseMac:{MEMBER}"));
                assert_eq!(device.version, "21.1.0.4");
                assert_eq!(device.build, "0.0.3");
                assert_eq!(self.sends.fetch_add(1, SeqCst), 0);
                if matches!(self.reply, Reply::Lose) {
                    self.state.store(2, SeqCst);
                    return Err(Problem::new(
                        Class::Unavailable,
                        "fixture.lost-reply",
                        "lost reply",
                    )
                    .delivered(Delivery::MaybeDelivered));
                }
                self.state.store(1, SeqCst);
                String::new()
            }
            Some(command) if command.starts_with("run util bash -c") => {
                let encoded = command
                    .split_once("<(echo ")
                    .unwrap()
                    .1
                    .split_once(" |")
                    .unwrap()
                    .0;
                let script = String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap();
                assert!(script.contains(&format!("sha256sum -- /shared/images/{IMAGE}")));
                format!(
                    "{}  /shared/images/{IMAGE}\n\n__bigip_shell_status=0\n",
                    *self.digest.lock().unwrap()
                )
            }
            command => panic!("unexpected tmsh command {command:?}"),
        };
        Ok(TmshReply {
            stdout,
            exit: Some(0),
            ..TmshReply::default()
        })
    }
    fn protects_replies(&self) -> bool {
        true
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn draft_unit(fixture: &Arc<Fixture>) -> Unit {
    let mut transaction = device(fixture)
        .software_install(IMAGE, SHA256, "HD1.2", None)
        .unwrap();
    transaction.load(&Call::new()).unwrap();
    let preview = transaction.preview();
    unproven::check(&preview);
    preview.units_for_execution()[0].clone()
}

/// WB-087: a record that is for another build is no record.
#[test]
fn the_preview_refuses_an_install_on_a_build_without_a_record() {
    let fixture = Fixture::new(Reply::Acknowledge);
    let call = Call::new();
    let mut install = device(&fixture)
        .software_install(IMAGE, SHA256, "HD1.2", None)
        .unwrap();
    let recorded = {
        install.load(&call).unwrap();
        install.preview().blockers.is_empty()
    };

    *fixture.build.lock().unwrap() = Some("0.0.9");
    install.load(&call).unwrap();
    let preview = install.preview();
    let [blocker] = &preview.blockers[..] else {
        panic!("{:?}", preview.blockers)
    };
    assert_eq!(blocker.code, "bigip.qualify.capability");
    assert_eq!(
        blocker.message.contains("on 21.1.0.4 0.0.9"),
        recorded,
        "{blocker:?}"
    );
    install.accept_irreversible();
    let refused = install.submit(&call).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.qualify.capability");
    assert_eq!(fixture.sends.load(SeqCst), 0);

    // A device that does not tell its build leaves the check to the commit.
    for build in [None, Some("")] {
        *fixture.build.lock().unwrap() = build;
        install.load(&call).unwrap();
        assert_eq!(install.preview().blockers.is_empty(), recorded);
    }

    *fixture.build.lock().unwrap() = Some("0.0.3");
    install.load(&call).unwrap();
    assert_eq!(install.preview().blockers.is_empty(), recorded);
}

#[test]
fn the_preview_requires_an_explicitly_inactive_target_and_a_qualified_write_route() {
    let fixture = Fixture::new(Reply::Acknowledge);
    let device = device(&fixture);
    let call = Call::new();
    let inventory = device.software_inventory(&call).unwrap();
    assert_eq!(inventory.images[0].name, IMAGE);
    assert_eq!(inventory.volumes[0].active, Some(true));

    let mut install = device
        .software_install(IMAGE, SHA256, "HD1.2", None)
        .unwrap();
    assert_eq!(install.preview().requirements.len(), 1);
    install.load(&call).unwrap();
    let preview = install.preview();
    unproven::check(&preview);
    assert_eq!(preview.units[0].native, COMMAND);
    assert_eq!(preview.units[0].writes, ["device.software.volume.HD1.2"]);
    assert!(preview.units_for_execution()[0].device_wide());
    install.accept_irreversible();
    assert_eq!(
        install.submit(&call).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    assert_eq!(fixture.sends.load(SeqCst), 0);

    let mut active = device
        .software_install(IMAGE, SHA256, "HD1.1", None)
        .unwrap();
    active.load(&call).unwrap();
    assert!(!active.preview().is_ready());
    assert!(active.preview().blockers[0].message.contains("inactive"));
    assert!(
        device
            .software_install("../image.iso", SHA256, "HD1.2", None)
            .is_err()
    );
    assert!(
        device
            .software_install(IMAGE, SHA256, "HD1.2 reboot", None)
            .is_err()
    );
}

#[test]
fn only_a_new_volume_is_created() {
    let fixture = Fixture::new(Reply::Acknowledge);
    fixture.state.store(4, SeqCst);
    let device = device(&fixture);
    let preview = |volume: &str| {
        let mut install = device
            .software_install(IMAGE, SHA256, volume, None)
            .unwrap();
        install.load(&Call::new()).unwrap();
        install.preview()
    };
    let new = preview("HD1.2");
    unproven::check(&new);
    assert_eq!(new.units[0].native, format!("{COMMAND} create-volume"));
    assert!(
        new.irreversible[0]
            .message
            .contains("makes the boot volume HD1.2")
    );
    assert!(preview("HD2.1").blockers[0].message.contains("on a disk"));

    // Another writer makes the volume before the send.
    fixture.state.store(0, SeqCst);
    let outcome = TmshCodec::new(fixture.clone()).submit(
        &Call::new(),
        &new.units_for_execution()[0],
        "run",
        "attempt",
        &*fixture,
    );
    assert!(
        matches!(
            outcome,
            Outcome::NotCommitted {
                proof: Proof::NotSent,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(fixture.sends.load(SeqCst), 0);
}

#[test]
fn image_digest_and_current_target_are_rechecked_before_recording_a_send() {
    let call = Call::new();
    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    let codec = TmshCodec::new(fixture.clone());
    *fixture.digest.lock().unwrap() =
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    assert!(matches!(
        codec.submit(&call, &unit, "run", "attempt", &*fixture),
        Outcome::NotCommitted {
            proof: Proof::NotSent,
            ..
        }
    ));
    *fixture.digest.lock().unwrap() = SHA256;
    fixture.state.store(3, SeqCst);
    assert!(matches!(
        codec.submit(&call, &unit, "run", "attempt", &*fixture),
        Outcome::NotCommitted {
            proof: Proof::NotSent,
            ..
        }
    ));
    assert_eq!(fixture.sends.load(SeqCst), 0);
    assert!(fixture.receipt.lock().unwrap().is_none());
}

#[test]
fn installation_cannot_use_an_unprotected_connection() {
    struct Unprotected;

    impl TmshCarrier for Unprotected {
        fn run(&self, _: &Call, _: &TmshRequest) -> Result<TmshReply, Problem> {
            panic!("software installation contacted an unprotected carrier")
        }
    }

    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    let result =
        TmshCodec::new(Unprotected).submit(&Call::new(), &unit, "run", "attempt", &*fixture);
    let Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    } = result
    else {
        panic!("{result:?}");
    };
    assert_eq!(cause.code, "bigip.connection.carrier");
    assert!(fixture.receipt.lock().unwrap().is_none());
}

/// A call that ends before the install does.
fn short() -> Call {
    Call::within(Duration::from_millis(400))
}

#[test]
fn a_slow_install_is_read_until_it_is_complete() {
    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    *fixture.statuses.lock().unwrap() = vec![
        "not started",
        "waiting for product image",
        "installing 10.000 pct",
        "complete",
    ];
    let codec = TmshCodec::new(fixture.clone());
    let outcome = codec.submit(&Call::new(), &unit, "run", "attempt", &*fixture);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert_eq!(fixture.sends.load(SeqCst), 1);
}

#[test]
fn an_install_that_outlasts_the_call_stays_in_doubt_and_says_that_it_runs() {
    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    let codec = TmshCodec::new(fixture.clone());
    let outcome = codec.submit(&short(), &unit, "run", "attempt", &*fixture);
    let Outcome::InDoubt { cause, receipt, .. } = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(cause.code, "bigip.commit.unknown");
    assert!(cause.message.contains("installing 10.000 pct"), "{cause}");
    assert!(cause.message.contains("still runs"), "{cause}");
    // A later look sends nothing.
    fixture.state.store(2, SeqCst);
    let later = codec.resolve(&Call::new(), &unit, "run", "attempt", receipt.as_ref());
    assert!(matches!(later, Outcome::Committed { .. }), "{later:?}");
    assert_eq!(fixture.sends.load(SeqCst), 1);
}

#[test]
fn a_failed_install_ends_the_wait_with_the_text_of_the_device() {
    // The text is from F5 bug 871561.
    let failed = "failed (Software compatibility tests failed.)";
    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    *fixture.statuses.lock().unwrap() = vec!["installing 10.000 pct", failed];
    let codec = TmshCodec::new(fixture.clone());
    let outcome = codec.submit(&Call::new(), &unit, "run", "attempt", &*fixture);
    let receipt = fixture.receipt.lock().unwrap().clone();
    let again = codec.resolve(&Call::new(), &unit, "run", "attempt", receipt.as_ref());
    for outcome in [outcome, again] {
        let Outcome::Refused { problem, .. } = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(problem.code, "bigip.commit.failed");
        assert!(problem.message.contains(failed), "{problem}");
    }
    assert_eq!(fixture.sends.load(SeqCst), 1);
}

#[test]
fn recovery_observes_an_acknowledged_install_and_never_resends_an_uncertain_one() {
    let call = Call::new();
    for reply in [Reply::Acknowledge, Reply::Lose] {
        let fixture = Fixture::new(reply);
        let unit = draft_unit(&fixture);
        let codec = TmshCodec::new(fixture.clone());
        assert!(matches!(
            codec.submit(&short(), &unit, "run", "attempt", &*fixture),
            Outcome::InDoubt { .. }
        ));
        let saved = fixture.receipt.lock().unwrap().clone().unwrap().to_json();
        let receipt = Receipt::from_json(&saved).unwrap();
        fixture.state.store(2, SeqCst);
        let reopened = TmshCodec::new(fixture.clone());
        let recovered = reopened.resolve(&call, &unit, "run", "attempt", Some(&receipt));
        match reply {
            Reply::Acknowledge => {
                let Outcome::Committed { readback, .. } = recovered else {
                    panic!("{recovered:?}")
                };
                assert_eq!(readback.audit.unwrap().source, "tmsh-software-status");
            }
            Reply::Lose => assert!(matches!(recovered, Outcome::InDoubt { .. })),
        }
        assert_eq!(fixture.sends.load(SeqCst), 1);
    }
}

#[test]
fn matching_inventory_can_settle_only_on_the_original_install_member() {
    let call = Call::new();
    let fixture = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&fixture);
    let codec = TmshCodec::new(fixture.clone());
    assert!(matches!(
        codec.submit(&short(), &unit, "run", "attempt", &*fixture),
        Outcome::InDoubt { .. }
    ));
    let saved = fixture.receipt.lock().unwrap().clone().unwrap().to_json();
    let receipt = Receipt::from_json(&saved).unwrap();
    // The old decoder only reads step and sent in the single envelope.
    let old_wire = serde_json::json!({"single": {
        "step": saved["single"]["step"],
        "sent": saved["single"]["sent"],
    }});
    assert_eq!(
        Receipt::from_json(&old_wire),
        Some(Receipt::Single {
            step: 3,
            sent: true,
        })
    );
    let foreign = Fixture::new(Reply::Acknowledge);
    *foreign.member.lock().unwrap() = OTHER_MEMBER;
    foreign.state.store(2, SeqCst);
    let wrong = TmshCodec::new(foreign.clone());
    assert!(matches!(
        wrong.resolve(&call, &unit, "run", "attempt", Some(&receipt)),
        Outcome::InDoubt { cause, .. } if cause.code == "bigip.device.identity-changed"
    ));
    assert_eq!(foreign.volume_reads.load(SeqCst), 0);
    assert_eq!(foreign.sends.load(SeqCst), 0);

    fixture.state.store(2, SeqCst);
    let reopened = TmshCodec::new(fixture.clone());
    let reads_before = fixture.volume_reads.load(SeqCst);
    for unbound in [
        serde_json::json!({"single": {"step": 2, "sent": true}}),
        old_wire,
        serde_json::json!({"single": {
            "step": 3, "sent": true, "software_install": {"acknowledged": true},
        }}),
    ] {
        let unbound = Receipt::from_json(&unbound).unwrap();
        assert!(matches!(
            reopened.resolve(&call, &unit, "run", "attempt", Some(&unbound)),
            Outcome::InDoubt { cause, .. } if cause.code == "bigip.commit.unknown"
        ));
    }
    assert_eq!(fixture.volume_reads.load(SeqCst), reads_before);
    assert!(matches!(
        reopened.resolve(&call, &unit, "run", "attempt", Some(&receipt)),
        Outcome::Committed { .. }
    ));
    assert_eq!(fixture.sends.load(SeqCst), 1);
}

struct BootPreviewFixture {
    sync_mode: &'static str,
    member: Mutex<&'static str>,
    after: AtomicU8,
    /// The reads that fail after the reboot, before the target volume answers.
    down: AtomicU8,
    sends: AtomicU8,
    reply: Reply,
}

impl BootPreviewFixture {
    fn new(sync_mode: &'static str) -> Self {
        Self {
            sync_mode,
            member: Mutex::new(MEMBER),
            after: AtomicU8::new(0),
            down: AtomicU8::new(0),
            sends: AtomicU8::new(0),
            reply: Reply::Acknowledge,
        }
    }
}

const SOURCE_BOOT: &str = "f43117b3-09e7-4964-993b-3eff28ab95b5";
const TARGET_BOOT: &str = "02417473-b35a-4b13-9740-bee1d23cab07";
const REBOOT: &str = "reboot volume HD1.2";
const SOURCE_LISTING: &str = concat!(
    "sys software volume HD1.1 {\n active\n active-requested\n media {\n HD1.1 {\n default-boot-location\n }\n }\n}\n",
    "sys software volume HD1.2 {\n media {\n HD1.2 {\n media hd\n }\n }\n}\n",
);

impl TmshCarrier for BootPreviewFixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none());
        if self.sends.load(SeqCst) > 0 && self.down.load(SeqCst) > 0 {
            if self.down.fetch_sub(1, SeqCst) == 1 {
                self.after.store(1, SeqCst);
            }
            return Err(Problem::new(
                Class::Unavailable,
                "fixture.boots",
                "the device boots",
            ));
        }
        let after = self.after.load(SeqCst);
        let stdout = match request.command.as_deref() {
            Some("show sys version") => {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            }

            Some("list /cm device recursive self-device base-mac") => format!(
                "cm device /Common/edge {{\n self-device true\n base-mac {}\n}}\n",
                self.member.lock().unwrap()
            ),
            Some("show /cm sync-status field-fmt") => {
                format!("cm cmi-sync-status {{\n mode {}\n}}\n", self.sync_mode)
            }
            Some("show /sys hardware field-fmt") => {
                "sys hardware platform {\n marketing-name BIG-IP Virtual Edition\n}\nsys hardware system-info {\n platform Z100\n}\n".into()
            }
            Some("show /sys software status field-fmt") => {
                let status = if after > 0 {
                    format!("{}{}", ACTIVE.replace("active yes", "active no"), INSTALLED.replace("active no", "active yes"))
                } else {
                    format!("{ACTIVE}{INSTALLED}")
                };
                status.replace("status complete", "status complete\n licensed-version yes")
            }
            Some("list /sys software volume all-properties") => {
                if after > 0 {
                    SOURCE_LISTING.replace("HD1.1", "source").replace("HD1.2", "HD1.1").replace("source", "HD1.2")
                } else {
                    SOURCE_LISTING.into()
                }
            }
            Some(REBOOT) => {
                assert_eq!(self.sends.fetch_add(1, SeqCst), 0);
                if matches!(self.reply, Reply::Lose) {
                    return Err(Problem::new(Class::Unavailable, "fixture.lost-reply", "lost reply")
                        .delivered(Delivery::MaybeDelivered));
                }
                String::new()
            }
            Some("show /sys mcp-state") => "Sys::MCP State\nRunning Phase  running\n".into(),
            Some("show /sys ready field-fmt") => {
                "sys ready {\n config-ready yes\n license-ready yes\n provision-ready yes\n}\n".into()
            }
            Some(command) if command.starts_with("run util bash -c") => {
                let encoded = command.split_once("<(echo ").unwrap().1.split_once(" |").unwrap().0;
                let script = String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap();
                assert!(script.contains("cat /proc/sys/kernel/random/boot_id"));
                let boot_id = if after == 1 { TARGET_BOOT } else { SOURCE_BOOT };
                format!("{boot_id}\n\n__bigip_shell_status=0\n")
            }
            command => panic!("unexpected command in read-only software boot preview: {command:?}"),
        };
        Ok(TmshReply {
            stdout,
            exit: Some(0),
            ..TmshReply::default()
        })
    }

    fn protects_replies(&self) -> bool {
        true
    }
}

fn boot_request(
    action: bigip_control::baseline::software_boot::Action,
) -> bigip_control::baseline::software_boot::Switch {
    use bigip_control::baseline::{
        software::Release,
        software_boot::{Location, Switch},
    };

    let location = |volume: &str| Location {
        volume: volume.into(),
        release: Release {
            product: "BIG-IP".into(),
            version: "21.1.0.4".into(),
            build: "0.0.3".into(),
        },
    };
    Switch::new(action, location("HD1.1"), location("HD1.2")).unwrap()
}

#[test]
fn a_connection_without_a_reboot_writer_previews_a_boot_and_cannot_send_it() {
    let call = Call::new();
    let request = boot_request(bigip_control::baseline::software_boot::Action::Boot);
    let device = |sync_mode| {
        let driver = TmshDriver::new(Connection::tmsh(Arc::new(BootPreviewFixture::new(
            sync_mode,
        ))));
        Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory())
            .unwrap()
            .device("edge")
            .unwrap()
    };
    let standalone = device("standalone");
    let evidence = standalone.preview_software_boot(&call, &request).unwrap();
    assert_eq!(evidence.default_volume, "HD1.1");
    assert_eq!(evidence.volumes.len(), 2);

    let mut transaction = standalone.software_boot(&request, "preview");
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    assert!(!preview.is_ready());
    assert!(
        preview
            .blockers
            .iter()
            .any(|problem| problem.message.contains("reboot writer")),
        "{:?}",
        preview.blockers
    );
    assert!(
        preview
            .units
            .iter()
            .all(|unit| !unit.native.contains("reboot volume"))
    );

    let ha = device("high-availability");
    assert_eq!(
        ha.preview_software_boot(&call, &request)
            .unwrap_err()
            .problem()
            .class,
        Class::Unsupported
    );
}

struct BootJournal<'a> {
    store: &'a dyn bigip_execution::Store,
    run: &'a str,
}

impl Recorder for BootJournal<'_> {
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        let mut record = self.store.get(self.run)?.unwrap();
        assert_eq!(record.attempts[0].id, attempt);
        record.attempts[0].receipt = Some(receipt.to_json());
        self.store.put(&record)
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise submission and journal restart together"
)]
fn boot_recovery_needs_the_same_writer_and_appliance_and_a_new_boot_instance() {
    use bigip_adaptor::{Appliance, Bound, Writes};
    use bigip_control::baseline::software_boot::Action;
    use bigip_execution::{AttemptRecord, Executor, FileStore, RunState, Store};

    let ack = Reply::Acknowledge;
    for (case, action, reply, after, writer, member, state) in [
        (
            "boot",
            Action::Boot,
            ack,
            1,
            "lab",
            MEMBER,
            RunState::Committed,
        ),
        (
            "rollback",
            Action::Rollback,
            ack,
            1,
            "lab",
            MEMBER,
            RunState::Committed,
        ),
        (
            "lost",
            Action::Boot,
            Reply::Lose,
            1,
            "lab",
            MEMBER,
            RunState::Satisfied,
        ),
        (
            "lost-same-boot",
            Action::Boot,
            Reply::Lose,
            2,
            "lab",
            MEMBER,
            RunState::InDoubt,
        ),
        (
            "same-boot",
            Action::Boot,
            ack,
            2,
            "lab",
            MEMBER,
            RunState::InDoubt,
        ),
        (
            "other-writer",
            Action::Boot,
            ack,
            1,
            "other",
            MEMBER,
            RunState::InDoubt,
        ),
        (
            "other-appliance",
            Action::Boot,
            ack,
            1,
            "lab",
            OTHER_MEMBER,
            RunState::InDoubt,
        ),
    ] {
        let fixture = Arc::new(BootPreviewFixture {
            reply,
            ..BootPreviewFixture::new("standalone")
        });
        let connect = |writer| Connection::tmsh(fixture.clone()).with_reboot_writer(writer);
        let driver = TmshDriver::new(connect("lab"));
        let adaptor =
            Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory()).unwrap();
        let device = adaptor.device("edge").unwrap();
        let mut transaction = device.software_boot(&boot_request(action), case);
        let call = Call::new();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        unproven::check(&preview);
        let unit = &preview.units_for_execution()[0];
        assert!(unit.device_wide());
        assert_eq!(preview.units[0].native, REBOOT);
        transaction.accept_irreversible();
        assert_eq!(
            transaction.submit(&call).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );

        let bind = |codec: &Arc<TmshCodec<Connection>>| {
            Appliance::new(
                "edge",
                Bound::Codec(codec.clone()),
                Some(Writes {
                    source: codec.clone(),
                    transactions: codec.clone(),
                }),
            )
        };
        let codec = Arc::new(TmshCodec::new(connect("lab")));
        let appliance = bind(&codec);
        let directory =
            std::env::temp_dir().join(format!("bigip-reboot-{}-{case}", std::process::id()));
        let store = FileStore::open(&directory).unwrap();
        let run = Executor::new(&store, &appliance)
            .admit(
                case,
                &preview,
                &transaction.edits().cloned().collect::<Vec<_>>(),
            )
            .unwrap();
        let mut record = store.get(&run.0).unwrap().unwrap();
        let attempt = format!("{}.1", run.0);
        record.attempts.push(AttemptRecord {
            id: attempt.clone(),
            unit: unit.to_json(),
            receipt: None,
            revoked: false,
            index: 0,
        });
        store.put(&record).unwrap();
        // Exercise the codec with a real journal.
        let journal = BootJournal {
            store: &store,
            run: &run.0,
        };
        fixture.after.store(2, SeqCst);
        let refused = codec.submit(&call, unit, &run.0, &attempt, &journal);
        assert!(matches!(
            refused,
            Outcome::NotCommitted {
                proof: Proof::NotSent,
                ..
            }
        ));
        assert!(
            store.get(&run.0).unwrap().unwrap().attempts[0]
                .receipt
                .is_none()
        );
        assert_eq!(fixture.sends.load(SeqCst), 0);
        fixture.after.store(0, SeqCst);
        // The call ends before the device runs the target volume.
        let short = Call::within(Duration::from_millis(500));
        let outcome = codec.submit(&short, unit, &run.0, &attempt, &journal);
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
        drop(store);

        let store = FileStore::open(&directory).unwrap();
        let record = store.get(&run.0).unwrap().unwrap();
        let receipt = Receipt::from_json(record.attempts[0].receipt.as_ref().unwrap()).unwrap();
        assert_eq!(
            receipt,
            Receipt::Single {
                step: if matches!(reply, Reply::Lose) { 1 } else { 2 },
                sent: true
            }
        );
        fixture.after.store(after, SeqCst);
        *fixture.member.lock().unwrap() = member;
        let reopened = bind(&Arc::new(TmshCodec::new(connect(writer))));
        let recovered = Executor::new(&store, &reopened).drive(&call, &run).unwrap();
        assert_eq!(recovered.state, state, "{case}");
        assert_eq!(fixture.sends.load(SeqCst), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn an_acknowledged_boot_waits_until_the_target_volume_answers() {
    let fixture = Arc::new(BootPreviewFixture {
        down: AtomicU8::new(2),
        ..BootPreviewFixture::new("standalone")
    });
    let connection = Connection::tmsh(fixture.clone()).with_reboot_writer("lab");
    let adaptor = Adaptor::open(
        [("edge", Driver::from(TmshDriver::new(connection.clone())))],
        Providers::in_memory(),
    )
    .unwrap();
    let request = boot_request(bigip_control::baseline::software_boot::Action::Boot);
    let mut transaction = adaptor
        .device("edge")
        .unwrap()
        .software_boot(&request, "wait");
    let call = Call::new();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let unit = &preview.units_for_execution()[0];
    let kept = kept::Kept::beside(TmshCodec::new(connection));
    let receipts = Receipts::default();
    let outcome = kept
        .writes()
        .submit(&call, unit, "run", "attempt", &receipts);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    kept.is_empty(0);
    assert_eq!(receipts.0.lock().unwrap().len(), 2);
    assert_eq!(fixture.sends.load(SeqCst), 1);
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}
