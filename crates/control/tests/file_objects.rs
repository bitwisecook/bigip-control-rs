// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The install of a file, the switch of a reference and the removal of the
//! earlier file, against one fixture device with a tmsh carrier and a shell.

mod unproven;

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Step, Transactions as _, Unit};
use bigip_control::baseline::file_objects::{
    self, FileKind, FileObject, FileStep, Observed, RecordType,
};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers, Transaction};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_object::ObjectRef;
use bigip_planner::Edit;
use bigip_secrets::{SecretValue, SuppliedSecrets};
use bigip_transport::{
    HttpExchange, HttpReply, HttpRequest, ShellCarrier, ShellReply, ShellRequest, TmshCarrier,
    TmshReply, TmshRequest,
};

const PEM_KEY: &str = "-----BEGIN PRIVATE KEY-----\nc2VjcmV0LWtleQ==\n-----END PRIVATE KEY-----\n";
const PEM_CERT: &str = "-----BEGIN CERTIFICATE-----\ncHVibGlj\n-----END CERTIFICATE-----\n";
const RECORDS: &str = "\"a.example\" := \"one\",\n\"it's $x [y]\" := \"two\",\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Acknowledge,
    LoseAfterEffect,
    LoseBeforeEffect,
    /// The device refuses the file, and its text repeats the content.
    Refuse,
    /// tmsh lost mcpd, so its text has no message ID.
    Disconnect,
}

struct State {
    reply: Reply,
    /// The content of each file, by `KIND NAME`.
    files: BTreeMap<String, String>,
    record_type: &'static str,
    owner: &'static str,
    /// What a data group or a profile names, by header and field.
    references: BTreeMap<(&'static str, &'static str), String>,
    sent: Vec<String>,
}

struct Fixture {
    /// Holds the fences of a transaction.
    fences: bigip_transport_fixture::Device,
    state: Mutex<State>,
    recorded: Mutex<Vec<Receipt>>,
}

const GROUP: &str = "ltm data-group external Common/hosts";
const PROFILE: &str = "ltm profile client-ssl Common/web";

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.recorded.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

fn lost() -> Problem {
    Problem::new(Class::Unavailable, "fixture.lost-reply", "lost reply")
        .delivered(Delivery::MaybeDelivered)
}

fn answered(stdout: &str) -> TmshReply {
    TmshReply {
        stdout: stdout.into(),
        exit: Some(0),
        ..TmshReply::default()
    }
}

fn failure(text: &str) -> TmshReply {
    TmshReply {
        stderr: text.into(),
        exit: Some(1),
        ..TmshReply::default()
    }
}

/// The kind and the path in `sys file KIND NAME`.
fn file(words: &[&str]) -> String {
    let [kind, name] = words else {
        panic!("{words:?}");
    };
    format!("{kind} {}", name.trim_matches('"'))
}

impl State {
    fn used(&self, name: &str) -> bool {
        self.references.values().any(|used| used == name)
    }

    fn listed(&self, words: &[&str]) -> TmshReply {
        let key = file(words);
        let Some(content) = self.files.get(&key) else {
            return failure("01020036:3: The requested file was not found.");
        };
        let (kind, name) = key.split_once(" /").unwrap();
        let checksum = file_objects::checksum(content);
        let record_type = if kind == "data-group" {
            format!("    type {}\n", self.record_type)
        } else {
            String::new()
        };
        answered(&format!(
            "sys file {kind} {name} {{\n    app-service {}\n    checksum SHA1:{}:{}\n    revision 1\n{record_type}}}\n",
            self.owner, checksum.size, checksum.sha1
        ))
    }

    fn holder(&self, header: &str) -> TmshReply {
        let fields: Vec<_> = self
            .references
            .iter()
            .filter(|((holder, _), _)| *holder == header)
            .map(|((_, field), value)| format!("    {field} {}\n", &value[1..]))
            .collect();
        answered(&format!("{header} {{\n{}}}\n", fields.concat()))
    }

    /// Applies one `modify` of a holder. The device refuses a file that does
    /// not exist.
    fn switch(&mut self, line: &str) -> Result<(), String> {
        let words: Vec<_> = line.split_whitespace().collect();
        let holder = if line.contains("client-ssl") {
            PROFILE
        } else {
            GROUP
        };
        let body = words
            .iter()
            .position(|word| *word == "{")
            .map(|at| &words[at + 1..words.len() - 1])
            .unwrap();
        for pair in body.chunks(2) {
            let known = self
                .files
                .keys()
                .any(|key| key.ends_with(&format!(" {}", pair[1])));
            if !known {
                return Err(format!("01070712:3: file {} not found", pair[1]));
            }
            let field = self
                .references
                .iter_mut()
                .find(|((found, field), _)| *found == holder && *field == pair[0]);
            pair[1].clone_into(field.unwrap().1);
        }
        Ok(())
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let as3 = bigip_transport_fixture::without_as3_tmsh;
        if let Some(reply) = request.command.as_deref().and_then(as3) {
            return Ok(reply);
        }
        let mut state = self.state.lock().unwrap();
        if let Some(input) = &request.input {
            let lines = input.lines();
            let lines = lines.filter(|line| line.starts_with("modify") || line.contains(" ltm "));
            let taken =
                answered(&"Command added to the current transaction\n".repeat(lines.count()));
            if !input.contains("submit cli transaction") {
                return Ok(taken);
            }
            let (switches, fence): (Vec<_>, Vec<_>) = input.lines().partition(|line| {
                line.starts_with("modify ltm data-group external")
                    || line.starts_with("modify ltm profile")
            });
            for line in switches {
                state.sent.push(line.into());
                if let Err(refusal) = state.switch(line) {
                    return Ok(failure(&refusal));
                }
            }
            let request = TmshRequest {
                input: Some(format!("{}\n", fence.join("\n"))),
                command: None,
                secret: false,
            };
            return self.fences.run(call, &request).map(|_| taken);
        }
        let command = request.command.as_deref().unwrap();
        let words: Vec<_> = command.split_whitespace().collect();
        Ok(match words.as_slice() {
            [
                "cd",
                "/",
                ";",
                "list",
                "/sys",
                "file",
                object @ ..,
                "all-properties",
            ] => state.listed(object),
            ["cd", "/", ";", "list", "ltm", "data-group", "external", ..] => state.holder(GROUP),
            ["cd", "/", ";", "list", "ltm", "profile", "client-ssl", ..] => state.holder(PROFILE),
            ["show", "sys", "version"] => {
                answered("Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n")
            }
            ["list", "/cm", "device", "recursive", ..] => answered(
                "cm device /Common/a.example {\n self-device true\n base-mac 02:00:00:00:00:01\n}\n",
            ),
            ["delete", "/sys", "file", object @ ..] => {
                state.sent.push(command.into());
                let reply = state.reply;
                if reply == Reply::LoseBeforeEffect {
                    return Err(lost());
                }
                if state.used(object[1]) {
                    return Ok(failure("01071349:3: File object by name is in use."));
                }
                state.files.remove(&file(object));
                if reply == Reply::LoseAfterEffect {
                    return Err(lost());
                }
                answered("")
            }
            _ => return self.fences.run(call, request),
        })
    }

    fn protects_replies(&self) -> bool {
        true
    }

    fn protects_input(&self) -> bool {
        true
    }
}

/// What the real script did in a scratch folder.
struct Ran {
    exit: i32,
    stdout: Vec<u8>,
    /// The words of the import and the content that it got.
    import: Option<(String, String)>,
}

/// Runs the real script with a stub of tmsh, so the test covers its guards.
fn run_script(command: &str, input: &str, reply: Reply) -> Ran {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("bigip-file-{}-{next}", std::process::id()));
    let staged = folder.join("staged");
    std::fs::create_dir_all(&staged).unwrap();
    let folder_text = folder.display();
    let stub = match reply {
        Reply::Refuse => {
            r#"cat "$path" >&2; echo "01070712:3: cannot take $(cat "$path")" >&2; return 1"#
        }
        Reply::Disconnect => "echo 'The connection to mcpd has been lost' >&2; return 1",
        _ => "",
    };
    let script = format!(
        "tmsh() {{ path=${{@: -1}}; path=${{path#file:}}; \
         [ \"$(stat -c %a \"$(dirname \"$path\")\")\" = 700 ] || return 9; \
         {stub}\n echo \"$*\" > {folder_text}/words; cp \"$path\" {folder_text}/content; }}; {}",
        command.replace("/shared/tmp/", &format!("{}/", staged.display()))
    );
    let mut child = Command::new("bash")
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes());
    let output = child.wait_with_output().unwrap();
    // The script leaves nothing behind.
    assert_eq!(std::fs::read_dir(&staged).unwrap().count(), 0);
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
    let import = read("words").zip(read("content"));
    std::fs::remove_dir_all(folder).unwrap();
    Ran {
        exit: output.status.code().unwrap(),
        stdout: output.stdout,
        import,
    }
}

struct Shell(Arc<Fixture>);

impl ShellCarrier for Shell {
    fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        assert!(request.secret);
        let mut state = self.0.state.lock().unwrap();
        state.sent.push(request.command.clone());
        if state.reply == Reply::LoseBeforeEffect {
            return Err(lost());
        }
        let input = String::from_utf8(request.input.clone().unwrap()).unwrap();
        let ran = run_script(&request.command, &input, state.reply);
        if let Some((words, content)) = ran.import {
            let words: Vec<_> = words.split_whitespace().collect();
            assert_eq!(words[..3], ["create", "/sys", "file"]);
            state.files.insert(file(&words[3..5]), content);
        }
        if state.reply == Reply::LoseAfterEffect {
            return Err(lost());
        }
        Ok(ShellReply {
            exit: Some(ran.exit),
            stdout: ran.stdout,
            ..ShellReply::default()
        })
    }
}

struct Lab {
    fixture: Arc<Fixture>,
    secrets: Arc<SuppliedSecrets>,
}

fn object(kind: FileKind, name: &str) -> FileObject {
    FileObject {
        kind,
        name: name.into(),
    }
}

impl Lab {
    fn new(reply: Reply) -> Self {
        let files = [
            ("data-group /Common/hosts-1", "\"old\" := \"1\",\n"),
            ("ssl-cert /Common/web-1.crt", "old certificate\n"),
            ("ssl-key /Common/web-1.key", "old key\n"),
        ];
        let references = [
            ((GROUP, "external-file-name"), "/Common/hosts-1"),
            ((PROFILE, "cert"), "/Common/web-1.crt"),
            ((PROFILE, "key"), "/Common/web-1.key"),
        ];
        Self {
            fixture: Arc::new(Fixture {
                fences: bigip_transport_fixture::Device::with_pool("/Common/none", &[]),
                state: Mutex::new(State {
                    reply,
                    files: files.map(|(key, text)| (key.into(), text.into())).into(),
                    record_type: "string",
                    owner: "none",
                    references: references.map(|(key, name)| (key, name.into())).into(),
                    sent: vec![],
                }),
                recorded: Mutex::default(),
            }),
            secrets: Arc::new(SuppliedSecrets::new()),
        }
    }

    fn device(&self) -> Device {
        let driver = TmshDriver::new(Connection::tmsh(self.fixture.clone()));
        Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory())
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
            .supply(
                SecretValue::from(value.to_owned()),
                &file_objects::checksum(value).sha1[..12],
            )
            .unwrap()
    }

    fn install(&self, kind: FileKind, name: &str, content: &str) -> FileStep {
        let records = (kind == FileKind::DataGroup).then_some(RecordType::String);
        file_objects::install(object(kind, name), self.token(content), content, records).unwrap()
    }

    fn remove(&self, kind: FileKind, name: &str) -> FileStep {
        let object = object(kind, name);
        let Observed::Present {
            checksum: Some(checksum),
            ..
        } = self.device().file_object(&Call::new(), &object).unwrap()
        else {
            panic!("{name} is not there");
        };
        FileStep::Remove { object, checksum }
    }

    fn draft(&self, step: &FileStep) -> Transaction {
        self.device().ensure_file_object(step, None).unwrap()
    }

    fn switch(&self, kind: &str, name: &str, links: &[(&str, &str)]) -> Unit {
        let mut tx = self.device().transaction(None);
        for (field, file) in links {
            tx.set(&ObjectRef::new(kind, name), &[field], (*file).into());
        }
        unit(tx)
    }

    fn submit(&self, unit: &Unit) -> Outcome {
        self.codec()
            .submit(&Call::new(), unit, "run", "attempt", &*self.fixture)
    }

    fn run(&self, step: &FileStep) -> Outcome {
        self.submit(&unit(self.draft(step)))
    }

    fn reply(&self, reply: Reply) {
        self.fixture.state.lock().unwrap().reply = reply;
    }

    fn sent(&self) -> usize {
        self.fixture.state.lock().unwrap().sent.len()
    }

    fn has(&self, key: &str) -> bool {
        self.fixture.state.lock().unwrap().files.contains_key(key)
    }
}

fn unit(mut tx: Transaction) -> Unit {
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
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

fn committed(outcome: &Outcome) {
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
}

fn hides(shown: &str) {
    for part in ["c2VjcmV0LWtleQ", "PRIVATE KEY", "a.example"] {
        assert!(!shown.contains(part), "{shown}");
    }
}

/// The whole rotation: the new files, the switch, the way back, the switch
/// again, and the removal of the old certificate.
#[test]
fn a_new_certificate_goes_beside_the_old_one_and_a_profile_switches_to_it() {
    let lab = Lab::new(Reply::Acknowledge);
    let old = lab.remove(FileKind::SslCert, "/Common/web-1.crt");
    for (kind, name, content) in [
        (FileKind::SslCert, "/Common/web-2.crt", PEM_CERT),
        (FileKind::SslKey, "/Common/web-2.key", PEM_KEY),
    ] {
        let step = lab.install(kind, name, content);
        let unit = unit(lab.draft(&step));
        hides(&unit.to_json().to_string());
        committed(&lab.submit(&unit));
        assert!(satisfied(lab.draft(&step)));
    }
    let used = |pair: &str| {
        let state = lab.fixture.state.lock().unwrap();
        for (field, end) in [("cert", "crt"), ("key", "key")] {
            let name = format!("/Common/{pair}.{end}");
            assert_eq!(state.references[&(PROFILE, field)], name);
        }
    };
    used("web-1");
    let link = |pair: &str| {
        let (cert, key) = (format!("/Common/{pair}.crt"), format!("/Common/{pair}.key"));
        lab.switch(
            "ltm/profile/client-ssl",
            "/Common/web",
            &[("cert", &cert), ("key", &key)],
        )
    };
    let forward = link("web-2");
    // The device refuses one of the two without the other.
    let [Step::Tmsh { command }] = forward.steps.as_slice() else {
        panic!("{:?}", forward.steps);
    };
    assert!(
        command.contains("cert /Common/web-2.crt") && command.contains("key /Common/web-2.key")
    );
    // The way back is a full path. tmsh shows the name without its first slash.
    assert!(format!("{:?}", forward.operations[0].inverse).contains("\"/Common/web-1.crt\""));
    committed(&lab.submit(&forward));
    used("web-2");
    committed(&lab.submit(&link("web-1")));
    used("web-1");

    // The device keeps a file that a reference names.
    let outcome = lab.run(&old);
    assert!(matches!(outcome, Outcome::Refused { .. }), "{outcome:?}");
    assert!(lab.has("ssl-cert /Common/web-1.crt"));

    committed(&lab.submit(&link("web-2")));
    committed(&lab.run(&old));
    assert!(!lab.has("ssl-cert /Common/web-1.crt"));
    assert!(satisfied(lab.draft(&old)));
    hides(&lab.fixture.state.lock().unwrap().sent.concat());
}

/// tmsh refuses another file for a data group that exists. REST answers 200
/// and keeps the old one (LAB-94).
#[test]
fn a_data_group_takes_its_file_only_at_creation() {
    use bigip_control::driver::rest::RestDriver;

    let lab = Lab::new(Reply::Acknowledge);
    committed(&lab.run(&lab.install(FileKind::DataGroup, "/Common/hosts-2", RECORDS)));
    let sent = lab.sent();
    let rest = RestDriver::new(Connection::exchange(Group));
    let rest = Adaptor::open([("edge", Driver::from(rest))], Providers::in_memory()).unwrap();
    for device in [lab.device(), rest.device("edge").unwrap()] {
        let mut tx = device.transaction(None);
        tx.set(
            &ObjectRef::new("ltm/data-group/external", "/Common/hosts"),
            &["external-file-name"],
            "/Common/hosts-2".into(),
        );
        let problem = blocker(tx);
        assert_eq!(problem.class, Class::Unsupported);
        assert_eq!(problem.code, "bigip.units.field");
        assert!(problem.message.contains("only at creation"), "{problem:?}");
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
    assert_eq!(lab.sent(), sent);
}

/// A data group that names its file. It takes only reads.
struct Group;

impl HttpExchange for Group {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let body = r#"{"kind":"tm:ltm:data-group:external:externalstate","name":"hosts","partition":"Common","fullPath":"/Common/hosts","generation":1,"externalFileName":"/Common/hosts-1","type":"string"}"#;
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.into(),
        })
    }
}

/// The way that works: a new data group with the new file, which an iRule
/// can name in place of the old one.
#[test]
fn a_new_data_group_takes_the_new_file() {
    use bigip_adaptor::codec::{rest, tmsh};
    use bigip_object::{Observation, Presence, Provenance};

    let key = ObjectRef::new("ltm/data-group/external", "/Common/hosts-b");
    let provenance = Provenance {
        source: "rest".into(),
        revision: Some(1),
        complete: true,
    };
    let old = Observation::present("edge", key.clone(), provenance);
    let mut absent = old.clone();
    absent.presence = Presence::Absent;
    let edits = [Edit::Add {
        key: key.clone(),
        fields: BTreeMap::from([("external-file-name".into(), "/Common/hosts-2".into())]),
    }];
    let baselines = BTreeMap::from([(key.clone(), absent)]);
    let preview = bigip_adaptor::appliance::preview(&baselines, &edits, None);
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let change = bigip_adaptor::port::ChangeSet {
        operations: bigip_planner::plan(&baselines, &edits).operations,
        baselines: baselines.into_values().collect(),
    };
    let steps = |units: Vec<Unit>| format!("{:?}", units[0].steps);
    let shown = steps(tmsh::units(&change).unwrap());
    assert!(shown.contains("create ltm data-group external /Common/hosts-b"));
    assert!(
        shown.contains("external-file-name /Common/hosts-2"),
        "{shown}"
    );
    let shown = steps(rest::units(&change).unwrap());
    assert!(shown.contains("externalFileName"), "{shown}");

    // A delete and a create of one group can leave a group that nobody can
    // read, so they are never in one plan.
    let [add] = edits;
    let again = [Edit::Delete { key: key.clone() }, add];
    let baselines = BTreeMap::from([(key, old)]);
    let preview = bigip_adaptor::appliance::preview(&baselines, &again, None);
    assert_eq!(preview.blockers[0].code, "bigip.preview.exists");
}

#[test]
fn no_file_step_runs_without_a_capability_record() {
    let lab = Lab::new(Reply::Acknowledge);
    for step in [
        lab.install(FileKind::SslKey, "/Common/web-2.key", PEM_KEY),
        lab.remove(FileKind::DataGroup, "/Common/hosts-1"),
    ] {
        let mut tx = lab.draft(&step);
        tx.load(&Call::new()).unwrap();
        tx.accept_irreversible();
        hides(&format!("{:?}", tx.preview()));
        assert_eq!(
            tx.submit(&Call::new()).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );
    }
    assert_eq!(lab.sent(), 0);
}

#[test]
fn a_lost_reply_is_settled_by_a_read_and_never_sent_again() {
    for install in [true, false] {
        for reply in [Reply::LoseAfterEffect, Reply::LoseBeforeEffect] {
            let lab = Lab::new(reply);
            let step = if install {
                lab.install(FileKind::SslKey, "/Common/web-2.key", PEM_KEY)
            } else {
                lab.fixture.state.lock().unwrap().references.clear();
                lab.remove(FileKind::SslKey, "/Common/web-1.key")
            };
            let unit = unit(lab.draft(&step));
            let outcome = lab.submit(&unit);
            assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
            hides(&format!("{outcome:?}"));
            let receipt = lab.fixture.recorded.lock().unwrap()[0].clone();
            let settled =
                lab.codec()
                    .resolve(&Call::new(), &unit, "run", "attempt", Some(&receipt));
            if reply == Reply::LoseAfterEffect {
                assert!(matches!(settled, Outcome::Satisfied { .. }), "{settled:?}");
            } else {
                assert!(matches!(settled, Outcome::InDoubt { .. }), "{settled:?}");
            }
            assert_eq!(lab.sent(), 1);
        }
    }
}

#[test]
fn a_refusal_names_its_message_id_and_never_the_content() {
    let lab = Lab::new(Reply::Refuse);
    let step = lab.install(FileKind::SslKey, "/Common/web-2.key", PEM_KEY);
    let outcome = lab.run(&step);
    hides(&format!("{outcome:?}"));
    let Outcome::Refused { problem, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(problem.native.message_id.as_deref(), Some("01070712"));

    // tmsh gives the same status when it loses mcpd, and the import can still
    // finish.
    lab.reply(Reply::Disconnect);
    let outcome = lab.run(&step);
    assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
}

#[test]
fn a_second_writer_keeps_its_file() {
    let lab = Lab::new(Reply::Acknowledge);
    let step = lab.install(FileKind::SslCert, "/Common/web-2.crt", PEM_CERT);
    let install = unit(lab.draft(&step));
    let remove = unit(lab.draft(&lab.remove(FileKind::SslCert, "/Common/web-1.crt")));
    {
        let mut state = lab.fixture.state.lock().unwrap();
        for name in ["/Common/web-1.crt", "/Common/web-2.crt"] {
            state
                .files
                .insert(format!("ssl-cert {name}"), "other".into());
        }
    }
    for unit in [install, remove] {
        let outcome = lab.submit(&unit);
        assert!(
            matches!(
                &outcome,
                Outcome::NotCommitted {
                    proof: Proof::Stale,
                    ..
                }
            ),
            "{outcome:?}"
        );
    }
    assert_eq!(lab.sent(), 0);
    let problem = blocker(lab.draft(&step));
    assert_eq!(problem.code, "bigip.preview.exists");
    assert!(problem.message.contains("new name"));
    let FileStep::Install { checksum, .. } = step else {
        unreachable!();
    };
    let stale = FileStep::Remove {
        object: object(FileKind::SslCert, "/Common/web-1.crt"),
        checksum,
    };
    assert_eq!(blocker(lab.draft(&stale)).code, "bigip.preview.changed");
}

#[test]
fn a_file_of_an_application_service_stays() {
    let lab = Lab::new(Reply::Acknowledge);
    let step = lab.remove(FileKind::SslKey, "/Common/web-1.key");
    lab.fixture.state.lock().unwrap().owner = "Common/app.app/app";
    assert_eq!(blocker(lab.draft(&step)).code, "bigip.ownership.other");
}

#[test]
fn the_script_imports_only_the_whole_content() {
    let lab = Lab::new(Reply::Acknowledge);
    let unit = unit(lab.draft(&lab.install(FileKind::DataGroup, "/Common/hosts-2", RECORDS)));
    let Step::Shell { command, .. } = &unit.steps[0] else {
        panic!("an install is one shell command");
    };
    let ran = run_script(command, RECORDS, Reply::Acknowledge);
    assert_eq!(ran.exit, 0);
    let (words, content) = ran.import.unwrap();
    assert!(
        words.starts_with(
            "create /sys file data-group /Common/hosts-2 type string source-path file:/"
        )
    );
    assert_eq!(content, RECORDS);
    let ran = run_script(command, &RECORDS[..10], Reply::Acknowledge);
    assert_eq!((ran.exit, ran.import), (4, None));
}

#[test]
fn content_or_a_carrier_that_does_not_fit_sends_nothing() {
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
    let key = object(FileKind::SslKey, "/Common/web-2.key");
    let other = file_objects::install(key.clone(), lab.token("other"), PEM_KEY, None).unwrap();
    not_sent(lab.run(&other), "bigip.file.digest");
    let good = unit(lab.draft(&lab.install(key.kind, &key.name, PEM_KEY)));
    let bare = TmshCodec::new(lab.fixture.clone()).with_secrets(lab.secrets.clone());
    not_sent(
        bare.submit(&Call::new(), &good, "run", "attempt", &*lab.fixture),
        "bigip.connection.carrier",
    );
    assert_eq!(lab.sent(), 0);
    assert!(lab.fixture.recorded.lock().unwrap().is_empty());

    let token = || lab.token(PEM_KEY);
    let string = Some(RecordType::String);
    for (kind, name, content, records) in [
        // A key in a certificate file is readable by more accounts.
        (FileKind::SslCert, "/Common/web-2.crt", PEM_KEY, None),
        (FileKind::SslKey, "web-2.key", PEM_KEY, None),
        (FileKind::SslKey, "/Common/web;reboot", PEM_KEY, None),
        (FileKind::SslKey, "/Common/../web.key", PEM_KEY, None),
        (FileKind::SslKey, "/Common/web-2.key", "", None),
        (FileKind::SslKey, "/Common/web-2.key", PEM_KEY, string),
        (FileKind::DataGroup, "/Common/hosts-2", RECORDS, None),
    ] {
        let problem =
            file_objects::install(object(kind, name), token(), content, records).unwrap_err();
        assert_eq!(problem.class, Class::Invalid, "{name}");
        hides(&format!("{problem:?}"));
    }
}
