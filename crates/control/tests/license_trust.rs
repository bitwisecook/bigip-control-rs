// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Licence and trust steps against one fixture device with a tmsh carrier
//! and a shell.

use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions as _, Unit};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_control::baseline::license::{self, LicenseFile, LicenseStep, Running};
use bigip_control::baseline::trust::{AddPeer, Authority};
use bigip_control::blocking::{Adaptor, Device, Drivers, Providers, Transaction};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_execution::{AttemptRecord, Executor, FileStore, RunState, Store};
use bigip_secrets::{SecretValue, SuppliedSecrets};
use bigip_transport::{
    ShellCarrier, ShellReply, ShellRequest, TmshCarrier, TmshReply, TmshRequest,
};

const OLD_KEY: &str = "OLDKY-00000-00000-00000-0000000";
const NEW_KEY: &str = "NEWKY-11111-11111-11111-1111111";
const PASSWORD: &str = "pass \"word\"; $x [y]";
const PRINT: &str = "00112233445566778899aabbccddeeff00112233";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Acknowledge,
    LoseAfterEffect,
    LoseBeforeEffect,
    /// The file is in place, and the shell ends before the reload.
    LoseBeforeReload,
    RefuseWithSecret,
}

struct State {
    file: Option<String>,
    /// The key, the service-check date and the end date.
    running: Option<(String, String, Option<String>)>,
    ready: bool,
    shell: bool,
    peers: Vec<(String, String)>,
    member: &'static str,
    /// What each write carried: the command line and the input.
    sent: Vec<(String, String)>,
}

struct Fixture {
    reply: Mutex<Reply>,
    protects_input: bool,
    state: Mutex<State>,
    recorded: Mutex<Vec<Receipt>>,
}

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.recorded.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

fn hex(text: &str) -> String {
    bigip_adaptor::files::Digest::of(text.as_bytes())
        .as_str()
        .to_owned()
}

fn text(key: &str, checked: &str, end: &str) -> String {
    format!(
        "Auth vers :                        5b\n#       Install this file as \"/config/bigip.license\".\nUsage :                            Evaluation\nactive module :                    LTM, VE|{key}-ADD|Rate Shaping\nLicensed date :                    {checked}\nLicense end :                      {end}\nService check date :               {checked}\nRegistration Key :                 {key}\nPlatform ID :                      Z100\nAuthorization :                    00ff00ff\n"
    )
}

fn failure(text: &str) -> TmshReply {
    TmshReply {
        stderr: text.into(),
        exit: Some(1),
        ..TmshReply::default()
    }
}

fn lost() -> Problem {
    Problem::new(Class::Unavailable, "fixture.lost-reply", "lost reply")
        .delivered(Delivery::MaybeDelivered)
}

impl Fixture {
    fn new(reply: Reply) -> Arc<Self> {
        let old = text(OLD_KEY, "20250101", "20260101");
        Arc::new(Self {
            reply: Mutex::new(reply),
            protects_input: true,
            state: Mutex::new(State {
                file: Some(old),
                running: Some((
                    OLD_KEY.into(),
                    "2025/01/01".into(),
                    Some("2026/01/01".into()),
                )),
                ready: true,
                shell: true,
                peers: vec![],
                member: "02:00:00:00:00:01",
                sent: vec![],
            }),
            recorded: Mutex::default(),
        })
    }

    fn sent(&self) -> usize {
        self.state.lock().unwrap().sent.len()
    }

    /// Loads the licence file, as `reloadlic` does.
    fn load(state: &mut State) {
        let file = state.file.clone().unwrap();
        let field = |name: &str| {
            file.lines()
                .find_map(|line| line.strip_prefix(name)?.split_once(':'))
                .map(|(_, value)| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let day = |text: String| format!("{}/{}/{}", &text[..4], &text[4..6], &text[6..]);
        state.running = Some((
            field("Registration Key").unwrap(),
            field("Service check date").map(day).unwrap(),
            field("License end").map(day),
        ));
    }

    fn write(&self, input: &str) -> Result<TmshReply, Problem> {
        let mut state = self.state.lock().unwrap();
        state.sent.push((String::new(), input.into()));
        let reply = *self.reply.lock().unwrap();
        if reply == Reply::RefuseWithSecret {
            return Ok(TmshReply {
                stdout: format!("01070712:3: cannot take {input}"),
                exit: Some(0),
                ..TmshReply::default()
            });
        }
        if reply != Reply::LoseBeforeEffect {
            if let Some(key) = input
                .trim()
                .strip_prefix("install /sys license registration-key ")
            {
                state.file = Some(text(key, "20261222", ""));
                Self::load(&mut state);
            } else {
                assert!(input.starts_with("run /cm add-to-trust ca-device device 192.0.2.2 device-name b.example sha1-fingerprint"));
                state
                    .peers
                    .push(("Common/b.example".into(), "192.0.2.2".into()));
            }
        }
        if reply == Reply::Acknowledge {
            return Ok(TmshReply {
                exit: Some(0),
                ..TmshReply::default()
            });
        }
        Err(lost())
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        if let Some(input) = &request.input {
            assert!(request.secret && request.command.is_none());
            return self.write(input);
        }
        let state = self.state.lock().unwrap();
        let stdout = match request.command.as_deref().unwrap() {
            "show sys version" => {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            }
            "list /cm device recursive self-device base-mac" => format!(
                "cm device /Common/a.example {{\n self-device true\n base-mac {}\n}}\n",
                state.member
            ),
            "show /sys license field-fmt" => match &state.running {
                // 21.1.0.4 exits 0 here (LAB-08).
                None => "Can't load license, may not be operational\n".into(),
                Some((key, checked, end)) => format!(
                    "sys license {{\n{} licensed-version 21.1.0\n registration-key {key}\n service-check-date {checked}\n}}\n",
                    end.as_ref()
                        .map_or_else(String::new, |end| format!(" license-end-date {end}\n"))
                ),
            },
            "show /sys mcp-state" => "Sys::mcpd State:\nRunning Phase  running\n".into(),
            "show /sys ready field-fmt" => format!(
                "sys ready {{\n config-ready yes\n license-ready {}\n provision-ready yes\n}}\n",
                if state.ready { "yes" } else { "no" }
            ),
            "cd / ; list /cm device recursive self-device management-ip" => {
                let peers: Vec<_> = state
                    .peers
                    .iter()
                    .map(|(name, address)| {
                        format!("cm device {name} {{\n management-ip {address}\n self-device false\n}}\n")
                    })
                    .collect();
                let peers = peers.concat();
                format!(
                    "cm device Common/a.example {{\n management-ip 192.0.2.1\n self-device true\n}}\n{peers}"
                )
            }
            "cd / ; list /cm device-group recursive all-properties" => {
                "cm device-group Common/device_trust_group {\n devices none\n hidden true\n}\n"
                    .into()
            }
            "cd / ; list /cm trust-domain Common/Root ca-devices non-ca-devices" => format!(
                "cm trust-domain Common/Root {{\n ca-devices {{ Common/a.example {} }}\n non-ca-devices none\n}}\n",
                state
                    .peers
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            command => {
                // The digest of the licence file, through `run util bash`.
                let script = command
                    .strip_prefix("run util bash -c 'bash <(echo ")
                    .and_then(|rest| rest.split(' ').next())
                    .unwrap_or_else(|| panic!("unexpected command {command}"));
                let script = base64::engine::general_purpose::STANDARD
                    .decode(script)
                    .unwrap();
                assert!(
                    String::from_utf8(script)
                        .unwrap()
                        .contains("sha256sum < /config/bigip.license")
                );
                if !state.shell {
                    return Ok(failure("Error: Permission denied"));
                }
                let digest = state
                    .file
                    .as_deref()
                    .map_or("absent".into(), |file| format!("{}  -", hex(file)));
                format!("{digest}\n\n__bigip_shell_status=0\n")
            }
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

    fn protects_input(&self) -> bool {
        self.protects_input
    }
}

/// Runs the real script on a scratch folder, so the test covers its guards.
fn run_script(command: &str, input: &str, file: Option<&str>) -> (i32, Option<String>, bool) {
    use std::os::unix::fs::PermissionsExt as _;

    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("bigip-license-{}-{next}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("bigip.license");
    if let Some(file) = file {
        std::fs::write(&path, file).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    let script = format!(
        "reloadlic() {{ touch {0}/reloaded; }}; {1}",
        folder.display(),
        command
            .replace("/config/", &format!("{}/", folder.display()))
            // Only root can give a file to root.
            .replace("chown 0:0", "chown $(id -u):$(id -g)")
    );
    let mut child = Command::new("bash")
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // A script that refuses early closes its input.
    let _ = std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes());
    let exit = child.wait().unwrap().code().unwrap();
    let after = std::fs::read_to_string(&path).ok();
    if after.is_some() {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, if file.is_some() { 0o640 } else { 0o600 });
    }
    let reloaded = folder.join("reloaded").exists();
    assert!(!folder.join("bigip.license.control").exists());
    std::fs::remove_dir_all(folder).unwrap();
    (exit, after, reloaded)
}

struct Shell(Arc<Fixture>);

impl ShellCarrier for Shell {
    fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        assert!(request.secret);
        let input = String::from_utf8(request.input.clone().unwrap()).unwrap();
        let reply = *self.0.reply.lock().unwrap();
        let mut state = self.0.state.lock().unwrap();
        state.sent.push((request.command.clone(), input.clone()));
        if reply == Reply::LoseBeforeEffect {
            return Err(lost());
        }
        let (exit, after, reloaded) = run_script(&request.command, &input, state.file.as_deref());
        state.file = after;
        if reloaded && reply != Reply::LoseBeforeReload {
            Fixture::load(&mut state);
        }
        if reply == Reply::Acknowledge {
            return Ok(ShellReply {
                exit: Some(exit),
                ..ShellReply::default()
            });
        }
        Err(lost())
    }
}

struct Lab {
    fixture: Arc<Fixture>,
    secrets: Arc<SuppliedSecrets>,
}

impl Lab {
    fn new(reply: Reply) -> Self {
        Self::of(Fixture::new(reply))
    }

    fn of(fixture: Arc<Fixture>) -> Self {
        Self {
            fixture,
            secrets: Arc::new(SuppliedSecrets::new()),
        }
    }

    fn device(&self) -> Device {
        let driver = TmshDriver::new(Connection::tmsh(self.fixture.clone()));
        Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory())
            .unwrap()
            .device("edge")
            .unwrap()
    }

    fn codec(&self) -> TmshCodec<Arc<Fixture>> {
        TmshCodec::new(self.fixture.clone())
            .with_secrets(self.secrets.clone())
            .with_shell(Arc::new(Shell(self.fixture.clone())))
    }

    fn token(&self, value: &str) -> bigip_call::secret::SecretToken {
        self.secrets
            .supply(SecretValue::from(value.to_owned()), &hex(value)[..12])
            .unwrap()
    }

    fn activation(&self) -> LicenseStep {
        license::activation(self.token(NEW_KEY), NEW_KEY).unwrap()
    }

    fn reload(&self, text: &str) -> LicenseStep {
        license::reload(self.token(text), text).unwrap()
    }

    fn peer(&self) -> AddPeer {
        AddPeer {
            name: "/Common/b.example".into(),
            address: "192.0.2.2".into(),
            authority: Authority::Certificate,
            sha1_fingerprint: PRINT.into(),
            username: "admin".into(),
            password: self.token(PASSWORD),
        }
    }

    fn license_unit(&self, step: &LicenseStep) -> Unit {
        unit(self.device().ensure_license(step, None).unwrap())
    }

    fn submit(&self, unit: &Unit) -> Outcome {
        self.codec()
            .submit(&Call::new(), unit, "run", "attempt", &*self.fixture)
    }
}

fn unit(mut tx: Transaction) -> Unit {
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    preview.units_for_execution()[0].clone()
}

fn blocker(mut tx: Transaction) -> Problem {
    tx.load(&Call::new()).unwrap();
    tx.preview().blockers[0].clone()
}

fn satisfied(mut tx: Transaction) -> bool {
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    preview.is_ready() && preview.units.is_empty()
}

fn hides(shown: &str) {
    for secret in [OLD_KEY, NEW_KEY, PASSWORD, "00ff00ff"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}

#[test]
fn previews_name_the_secret_and_submission_stays_refused() {
    let lab = Lab::new(Reply::Acknowledge);
    let device = lab.device();
    let call = Call::new();
    let new = text(NEW_KEY, "20261222", "20271222");
    for (tx, native, effect) in [
        (
            device.ensure_license(&lab.activation(), None).unwrap(),
            "install /sys license registration-key <secret ",
            "licence server",
        ),
        (
            device.ensure_license(&lab.reload(&new), None).unwrap(),
            "reloadlic",
            "replaces the licence file",
        ),
        (
            device.ensure_trusted_peer(&lab.peer(), None).unwrap(),
            "password <secret ",
            "changes both devices",
        ),
    ] {
        let mut tx = tx;
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert!(preview.is_ready(), "{:?}", preview.blockers);
        assert!(preview.units[0].native.contains(native));
        assert!(preview.units_for_execution()[0].device_wide());
        assert!(preview.irreversible[0].message.contains(effect));
        hides(&format!(
            "{preview:?} {}",
            preview.units_for_execution()[0].to_json()
        ));
        tx.accept_irreversible();
        assert_eq!(
            tx.submit(&call).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );
    }
    let state = device.license_state(&call).unwrap();
    assert!(matches!(state.running, Some(Running::Loaded(_))));
    hides(&format!("{state:?}"));
    assert_eq!(lab.fixture.sent(), 0);
}

#[test]
fn a_changed_licence_goes_once_and_then_needs_nothing() {
    let new = text(NEW_KEY, "20261222", "20271222");
    for offline in [false, true] {
        let lab = Lab::new(Reply::Acknowledge);
        let step = if offline {
            lab.reload(&new)
        } else {
            lab.activation()
        };
        let unit = lab.license_unit(&step);
        let outcome = lab.submit(&unit);
        assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
        hides(&format!("{outcome:?}"));
        {
            let state = lab.fixture.state.lock().unwrap();
            let (command, input) = &state.sent[0];
            hides(command);
            assert!(input.contains(NEW_KEY));
            if offline {
                assert_eq!(state.file.as_deref(), Some(new.as_str()));
            }
        }
        assert!(satisfied(lab.device().ensure_license(&step, None).unwrap()));
        assert_eq!(lab.fixture.sent(), 1);
    }
}

#[test]
fn a_device_without_a_licence_gets_its_first_one() {
    let new = text(NEW_KEY, "20261222", "");
    for offline in [false, true] {
        let lab = Lab::new(Reply::Acknowledge);
        {
            let mut state = lab.fixture.state.lock().unwrap();
            state.file = None;
            state.running = None;
        }
        let state = lab.device().license_state(&Call::new()).unwrap();
        assert_eq!(state.running, Some(Running::NotLoaded));
        assert_eq!(state.file, Some(LicenseFile::Absent));
        let step = if offline {
            lab.reload(&new)
        } else {
            lab.activation()
        };
        let unit = lab.license_unit(&step);
        assert!(matches!(lab.submit(&unit), Outcome::Committed { .. }));
    }
}

#[test]
fn the_reload_script_keeps_a_changed_file_and_refuses_a_cut_text() {
    let lab = Lab::new(Reply::Acknowledge);
    let old = text(OLD_KEY, "20250101", "20260101");
    let new = text(NEW_KEY, "20261222", "20271222");
    let unit = lab.license_unit(&lab.reload(&new));
    let bigip_adaptor::port::Step::Shell { command, .. } = &unit.steps[0] else {
        panic!("a reload is one shell command");
    };
    let run = |input: &str, file: Option<&str>| run_script(command, input, file);
    assert_eq!(run(&new, Some(&old)), (0, Some(new.clone()), true));
    assert_eq!(
        run(&new, Some("other\n")),
        (3, Some("other\n".into()), false)
    );
    assert_eq!(run(&new, None), (3, None, false));
    assert_eq!(run(&new[..40], Some(&old)), (4, Some(old.clone()), false));

    lab.fixture.state.lock().unwrap().file = None;
    let unit = lab.license_unit(&lab.reload(&new));
    let bigip_adaptor::port::Step::Shell { command, .. } = &unit.steps[0] else {
        panic!("a reload is one shell command");
    };
    assert!(command.contains("chown 0:0 "));
    assert_eq!(run_script(command, &new, None).0, 0);
    assert_eq!(run_script(command, &new, Some(&old)), (3, Some(old), false));
}

#[test]
fn a_secret_or_a_carrier_that_does_not_fit_sends_nothing() {
    let not_sent = |outcome: Outcome, code: &str| {
        let Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        } = outcome
        else {
            panic!("{outcome:?}");
        };
        assert_eq!(cause.code, code);
        hides(&format!("{cause:?}"));
    };
    let lab = Lab::new(Reply::Acknowledge);
    let new = text(NEW_KEY, "20261222", "20271222");

    // The token now gives another key or another text.
    let other = license::activation(lab.token(OLD_KEY), NEW_KEY).unwrap();
    not_sent(lab.submit(&lab.license_unit(&other)), "bigip.file.digest");
    let other = license::reload(lab.token("other"), &new).unwrap();
    not_sent(lab.submit(&lab.license_unit(&other)), "bigip.file.digest");

    // No shell, no resolver, or a password that ends the command.
    let unit_of_reload = lab.license_unit(&lab.reload(&new));
    let submit = |codec: TmshCodec<Arc<Fixture>>, unit: &Unit| {
        codec.submit(&Call::new(), unit, "run", "attempt", &*lab.fixture)
    };
    not_sent(
        submit(
            TmshCodec::new(lab.fixture.clone()).with_secrets(lab.secrets.clone()),
            &unit_of_reload,
        ),
        "bigip.connection.carrier",
    );
    not_sent(
        submit(
            TmshCodec::new(lab.fixture.clone()),
            &lab.license_unit(&lab.activation()),
        ),
        "bigip.secret.no-resolver",
    );
    let mut peer = lab.peer();
    peer.password = lab.token("one\nquit");
    let trust = unit(lab.device().ensure_trusted_peer(&peer, None).unwrap());
    not_sent(lab.submit(&trust), "bigip.secret.invalid-value");
    assert_eq!(lab.fixture.sent(), 0);
    assert!(lab.fixture.recorded.lock().unwrap().is_empty());

    let mut fixture = Arc::into_inner(Fixture::new(Reply::Acknowledge)).unwrap();
    fixture.protects_input = false;
    let open = Lab::of(Arc::new(fixture));
    not_sent(
        open.submit(&open.license_unit(&open.activation())),
        "bigip.secret.not-allowed",
    );
    let trust = unit(
        open.device()
            .ensure_trusted_peer(&open.peer(), None)
            .unwrap(),
    );
    not_sent(open.submit(&trust), "bigip.secret.not-allowed");
    assert_eq!(open.fixture.sent(), 0);
}

#[test]
fn a_refusal_that_repeats_the_secret_does_not_show_it() {
    let lab = Lab::new(Reply::RefuseWithSecret);
    let trust = unit(lab.device().ensure_trusted_peer(&lab.peer(), None).unwrap());
    for unit in [lab.license_unit(&lab.activation()), trust] {
        let outcome = lab.submit(&unit);
        assert!(matches!(outcome, Outcome::Refused { .. }), "{outcome:?}");
        hides(&format!("{outcome:?}"));
    }
}

#[test]
fn unusable_evidence_blocks_the_preview() {
    let incomplete = "bigip.preview.incomplete-baseline";
    let new = text(NEW_KEY, "20261222", "20271222");
    let lab = Lab::new(Reply::Acknowledge);
    lab.fixture.state.lock().unwrap().shell = false;
    let device = lab.device();
    let reload = device.ensure_license(&lab.reload(&new), None).unwrap();
    assert_eq!(blocker(reload).code, incomplete);
    // A key does not need the file.
    lab.license_unit(&lab.activation());

    lab.fixture.state.lock().unwrap().running = Some((NEW_KEY.into(), "unclear".into(), None));
    let activation = device.ensure_license(&lab.activation(), None).unwrap();
    assert_eq!(blocker(activation).code, incomplete);

    for bad in [
        new.replace("Authorization", "Other"),
        new.replace("Service check date", "Other"),
        new.replace("20271222", "soon"),
        format!("{new}Registration Key : {OLD_KEY}\n"),
        new.replace('\n', "\r\n"),
    ] {
        let problem = license::reload(lab.token(&bad), &bad).unwrap_err();
        assert_eq!(problem.class, Class::Invalid);
        hides(&format!("{problem:?}"));
    }
    for bad in ["", "abc", "AAAAA BBBBB", "AAAAA;quit"] {
        assert!(license::activation(lab.token(NEW_KEY), bad).is_err());
    }
}

#[test]
fn trust_refuses_a_peer_that_conflicts_and_accepts_one_that_matches() {
    let lab = Lab::new(Reply::Acknowledge);
    let device = lab.device();
    let peer = lab.peer();
    let unit_ = unit(device.ensure_trusted_peer(&peer, None).unwrap());
    let outcome = lab.submit(&unit_);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert_eq!(
        lab.fixture.state.lock().unwrap().sent[0].1,
        format!(
            "run /cm add-to-trust ca-device device 192.0.2.2 device-name b.example sha1-fingerprint {PRINT} username admin password {}\n",
            bigip_conf_tree::objects::quote(PASSWORD)
        )
    );
    assert!(satisfied(device.ensure_trusted_peer(&peer, None).unwrap()));

    let code = |peer: &AddPeer| blocker(device.ensure_trusted_peer(peer, None).unwrap()).code;
    let change = |edit: fn(&mut AddPeer)| {
        let mut peer = peer.clone();
        edit(&mut peer);
        peer
    };
    for conflict in [
        change(|peer| peer.address = "192.0.2.3".into()),
        change(|peer| peer.authority = Authority::Subordinate),
        change(|peer| peer.name = "/Common/c.example".into()),
    ] {
        assert_eq!(code(&conflict), "bigip.preview.exists", "{conflict:?}");
    }
    assert_eq!(
        code(&change(|peer| peer.name = "/Common/a.example".into())),
        "bigip.preview.path"
    );
    for invalid in [
        change(|peer| peer.name = "b.example".into()),
        change(|peer| peer.name = "/Common/b;quit".into()),
        change(|peer| peer.address = "b.example".into()),
        change(|peer| peer.sha1_fingerprint = "00:11".into()),
        change(|peer| peer.username = "admin quit".into()),
    ] {
        assert!(device.ensure_trusted_peer(&invalid, None).is_err());
    }
}

struct JournalReceipt<'a> {
    store: &'a FileStore,
    run: &'a str,
}

impl Recorder for JournalReceipt<'_> {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        let mut record = self.store.get(self.run)?.unwrap();
        record.attempts[0].receipt = Some(receipt.to_json());
        self.store.put(&record)
    }
}

/// Submits once, reopens the journal twice, and gives the settled state.
fn recover(name: &str, lab: &Lab, mut tx: Transaction, member: &'static str) -> RunState {
    let call = Call::new();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let edits: Vec<_> = tx.edits().cloned().collect();
    let codec = Arc::new(lab.codec());
    let appliance = Appliance::new(
        "edge",
        Bound::Codec(codec.clone()),
        Some(Writes {
            source: codec.clone(),
            transactions: codec.clone(),
        }),
    );
    let path = std::env::temp_dir().join(format!("bigip-step-{}-{name}", std::process::id()));
    let run = {
        let store = FileStore::open(&path).unwrap();
        let run = Executor::new(&store, &appliance)
            .admit("step", &preview, &edits)
            .unwrap();
        let unit = &preview.units_for_execution()[0];
        let attempt = format!("{}.1", run.0);
        let mut record = store.get(&run.0).unwrap().unwrap();
        record.attempts.push(AttemptRecord {
            id: attempt.clone(),
            unit: unit.to_json(),
            receipt: None,
            revoked: false,
            index: 0,
        });
        store.put(&record).unwrap();
        // Exercise the codec without giving the fixture a live capability.
        let recorder = JournalReceipt {
            store: &store,
            run: &run.0,
        };
        codec.submit(&call, unit, &run.0, &attempt, &recorder);
        run
    };
    lab.fixture.state.lock().unwrap().member = member;
    let mut states = Vec::new();
    for _ in 0..2 {
        let store = FileStore::open(&path).unwrap();
        states.push(
            Executor::new(&store, &appliance)
                .drive(&call, &run)
                .unwrap()
                .state,
        );
    }
    for entry in std::fs::read_dir(&path).unwrap() {
        let entry = entry.unwrap().path();
        if entry.is_file() {
            hides(&String::from_utf8_lossy(&std::fs::read(entry).unwrap()));
        }
    }
    std::fs::remove_dir_all(path).unwrap();
    assert_eq!(states[0], states[1]);
    assert_eq!(lab.fixture.sent(), 1, "{name}");
    states.remove(0)
}

#[test]
fn a_reopened_journal_settles_each_step_and_never_sends_again() {
    const LOCAL: &str = "02:00:00:00:00:01";
    const OTHER: &str = "02:00:00:00:00:02";
    let new = text(NEW_KEY, "20261222", "20271222");
    for (index, (reply, member, expected)) in [
        (Reply::Acknowledge, LOCAL, RunState::Committed),
        (Reply::LoseAfterEffect, LOCAL, RunState::Satisfied),
        (Reply::LoseBeforeEffect, LOCAL, RunState::InDoubt),
        (Reply::LoseAfterEffect, OTHER, RunState::InDoubt),
    ]
    .into_iter()
    .enumerate()
    {
        for step in ["activate", "reload", "trust"] {
            let lab = Lab::new(reply);
            let device = lab.device();
            let tx = match step {
                "activate" => device.ensure_license(&lab.activation(), Some("step")),
                "reload" => device.ensure_license(&lab.reload(&new), Some("step")),
                _ => device.ensure_trusted_peer(&lab.peer(), Some("step")),
            };
            let name = format!("{step}-{index}");
            assert_eq!(
                recover(&name, &lab, tx.unwrap(), member),
                expected,
                "{name}"
            );
        }
    }
}

#[test]
fn a_reload_that_stopped_before_its_end_stays_in_doubt() {
    const LOCAL: &str = "02:00:00:00:00:01";
    let new = text(NEW_KEY, "20261222", "20271222");
    let lab = Lab::new(Reply::LoseBeforeReload);
    let tx = lab
        .device()
        .ensure_license(&lab.reload(&new), Some("step"))
        .unwrap();
    assert_eq!(recover("stopped", &lab, tx, LOCAL), RunState::InDoubt);

    // The running licence had the same facts before, so they prove nothing.
    let same = format!("{}\n", text(OLD_KEY, "20250101", "20260101"));
    let lab = Lab::new(Reply::LoseBeforeReload);
    let tx = lab
        .device()
        .ensure_license(&lab.reload(&same), Some("step"))
        .unwrap();
    assert_eq!(recover("same-facts", &lab, tx, LOCAL), RunState::InDoubt);
}

/// A journal from before trust removal holds a peer without a tag.
#[test]
fn an_older_trust_record_still_reads_as_an_addition() {
    use bigip_control::baseline::trust::{Observed, TrustStep};
    let peer = Lab::new(Reply::Acknowledge).peer();
    let old = serde_json::to_string(&peer).unwrap();
    let step: TrustStep = serde_json::from_str(&old).unwrap();
    assert_eq!(step, TrustStep::Add(peer));
    assert_eq!(serde_json::to_string(&step).unwrap(), old);

    let partial = old.replace("\"username\"", "\"user\"");
    assert!(serde_json::from_str::<TrustStep>(&partial).is_err());
    let state = r#"{"local":"/Common/a","devices":{},"certificate":[],"subordinate":[]}"#;
    assert_eq!(
        serde_json::from_str::<Observed>(state).unwrap().groups,
        None
    );
}
