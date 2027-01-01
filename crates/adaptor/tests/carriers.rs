// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! tmsh over SSH, with a bash login and with a tmsh login, and tmsh over
//! shell-REST give the same view as REST and an archive, for every fixture.

mod support;

use std::sync::Arc;

use bigip_adaptor::{
    Bound, Read, View, codec::archive::ArchiveCodec, codec::rest::RestCodec,
    codec::tmsh::TmshCodec, load,
};
use bigip_call::{Call, Class, Delivery};
use bigip_driver_rest::RestDriver;
use bigip_driver_tmsh::TmshDriver;
use bigip_object::{FieldState, Observation, Presence};
use bigip_transport::{ShellCarrier, ShellRequest};
use bigip_transport_file::Bytes;
use bigip_transport_shell_over_rest::ShellOverRest;
use support::ssh::{Cut, Log, Login, REFUSED, serve, serve_cut, serve_logged};
use support::{Case, Device, cases};

fn view(case: &Case, bound: &Bound) -> View {
    load(&Call::new(), "east-a", bound, &Read::from(&case.keys)).unwrap()
}

/// The object without the fields that only the device sets, and without those that
/// the text left out and that have no known default. Each carrier but REST gives
/// the saved text here.
fn configured(object: &Observation, text: &Observation) -> Observation {
    let mut object = object.clone();
    object
        .fields
        .retain(|name, _| !matches!(text.field(name), FieldState::Unread(_)));
    let known = bigip_adaptor::schema().get(&object.key.kind).unwrap();
    let is_set_by_device = |name: &str| known.get(name).is_some_and(|field| field.device);
    object.fields.retain(|name, _| !is_set_by_device(name));
    for (name, part) in &mut object.parts {
        if let Some(text) = text.parts.get(name) {
            *part = configured(part, text);
        }
    }
    object
}

#[test]
fn every_carrier_gives_the_same_view_for_every_fixture() {
    for case in cases() {
        let case = Arc::new(case);
        let device = Device(case.clone());
        let bytes = Bytes::new("bigip.conf", case.saved.as_bytes().to_vec());
        let rest = view(
            &case,
            &Bound::Codec(Arc::new(RestCodec::new(device.clone()))),
        );
        let archive = view(
            &case,
            &Bound::Codec(Arc::new(ArchiveCodec::new(Arc::new(bytes)))),
        );
        let shell = ShellOverRest::new(RestDriver::new(device.clone()));
        let shell_over_rest = view(&case, &Bound::Codec(Arc::new(TmshCodec::new(shell))));
        let (bash, _bash_hosts) = serve(case.clone(), Login::Bash);
        let ssh_bash = view(&case, &Bound::Codec(Arc::new(TmshCodec::new(bash))));
        let (tmsh, _tmsh_hosts) = serve(case.clone(), Login::Tmsh);
        let ssh_tmsh = view(&case, &Bound::Codec(Arc::new(TmshCodec::new(tmsh))));
        let absent = case.keys.last().unwrap();
        assert_eq!(rest.observation(absent).unwrap().presence, Presence::Absent);
        for (carrier, other) in [
            ("archive", &archive),
            ("shell-over-rest", &shell_over_rest),
            ("ssh with bash", &ssh_bash),
            ("ssh with tmsh", &ssh_tmsh),
        ] {
            for key in &case.keys {
                let (r, o) = (
                    rest.observation(key).unwrap(),
                    other.observation(key).unwrap(),
                );
                let same = configured(r, o).same_facts(&configured(o, o));
                assert!(
                    same,
                    "{}: {carrier}: {key}\nrest {r:#?}\n{carrier} {o:#?}",
                    case.name
                );
            }
            let (all, others) = (rest.observations().keys(), other.observations().keys());
            assert!(all.eq(others), "{}: {carrier}", case.name);
        }
    }
}

/// The value is on the input of tmsh and in no command line: the process list
/// and the audit log of the device show a command line.
#[test]
fn a_secret_reaches_tmsh_only_as_input_over_ssh() {
    let line = "modify ltm monitor http /P/probe { password dummy-one }".to_owned();
    let case = Arc::new(cases().remove(0));
    for login in [Login::Bash, Login::Tmsh] {
        let log = Log::default();
        let (ssh, _hosts) = serve_logged(case.clone(), login, log.clone());
        TmshDriver::new(ssh)
            .secret_transaction(&Call::new(), "/P", std::slice::from_ref(&line))
            .unwrap();
        let log = log.lock().unwrap();
        let commands = log.iter().filter_map(|(command, _)| command.as_deref());
        for command in commands {
            assert!(!command.contains("dummy-one"), "{login:?}: {command}");
        }
        let inputs: Vec<&str> = log
            .iter()
            .map(|(_, input)| input.as_str())
            .filter(|input| input.contains("dummy-one"))
            .collect();
        let rehearsal = format!("cd /P\ncreate cli transaction\n{line}\n");
        let submit = format!("{rehearsal}submit cli transaction\n");
        assert_eq!(inputs, [rehearsal, submit], "{login:?}");
    }

    let shell = ShellOverRest::new(RestDriver::new(Device(case)));
    let refused = TmshDriver::new(shell)
        .secret_transaction(&Call::new(), "/P", &[line])
        .unwrap_err();
    assert_eq!(refused.code, "bigip.secret.not-allowed");
}

/// A connection that ends early gives no exit status. The request possibly
/// ran, so it is not a success and a change does not go again.
#[test]
fn a_cut_ssh_connection_is_a_lost_reply_and_not_a_success() {
    let call = Call::new();
    let line = ["modify ltm pool /P/checkout { description after }".to_owned()];
    for login in [Login::Bash, Login::Tmsh] {
        for cut in [Cut::Connection, Cut::Channel] {
            let log = Log::default();
            let (ssh, _hosts) = serve_cut(login, cut, log.clone());
            let driver = TmshDriver::new(ssh.clone());
            let changes = [
                driver.transaction(&call, "/P", &line).map(drop),
                driver.merge(&call, "ltm pool /P/new { }").map(drop),
                driver.secret_transaction(&call, "/P", &line),
                ShellCarrier::run(&ssh, &call, &ShellRequest::new("touch /tmp/x")).map(drop),
            ];
            for change in changes {
                let problem = change.expect_err("no exit status");
                assert_eq!(
                    problem.delivery,
                    Delivery::MaybeDelivered,
                    "{login:?} {cut:?}"
                );
                assert!(!problem.retryable(), "{problem:?}");
            }
            let seen = log.lock().unwrap();
            let count = |text: &str| seen.iter().filter(|(_, i)| i.contains(text)).count();
            assert_eq!(count("submit cli transaction"), 2, "{login:?} {cut:?}");
            assert_eq!(count("from-terminal"), 1, "{login:?} {cut:?}");
            drop(seen);
            // An empty output is not an empty configuration.
            let soon = Call::within(std::time::Duration::from_millis(500));
            assert!(driver.list_all(&soon, "ltm pool").is_err());
        }
    }
}

#[test]
fn a_refused_password_goes_once() {
    let log = Log::default();
    let case = Arc::new(cases().remove(0));
    let (mut ssh, _hosts) = serve_logged(case, Login::Bash, log.clone());
    ssh.password = "wrong".into();
    let driver = TmshDriver::new(ssh);
    let problem = driver.list_all(&Call::new(), "ltm pool").unwrap_err();
    assert_eq!(problem.class, Class::Unauthenticated, "{problem:?}");
    assert!(!problem.retryable());
    assert_eq!(*log.lock().unwrap(), [(None, REFUSED.to_owned())]);
}

#[test]
fn a_cut_during_the_probe_of_the_login_shell_is_a_lost_connection() {
    let log = Log::default();
    let (ssh, _hosts) = serve_cut(Login::Bash, Cut::Probe, log);
    let request = ShellRequest::new("touch /tmp/x");
    let problem = ShellCarrier::run(&ssh, &Call::new(), &request).unwrap_err();
    assert!(
        problem.message.contains("connection was lost"),
        "{problem:?}"
    );
    assert_eq!(problem.delivery, Delivery::NotSent);
}

#[test]
fn a_member_with_an_address_can_come_back_after_its_removal() {
    use bigip_object::ObjectRef;
    use bigip_planner::{Change, Edit, plan};

    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let case = Arc::new(support::five_kinds());
    let device = Device(case.clone());
    let shell = ShellOverRest::new(RestDriver::new(device.clone()));
    for bound in [
        Bound::Codec(Arc::new(RestCodec::new(device))),
        Bound::Codec(Arc::new(TmshCodec::new(shell))),
    ] {
        let baseline: bigip_object::Observation =
            view(&case, &bound).observation(&pool).unwrap().clone();
        let entry = baseline.parts.values().next().unwrap().key.clone();
        let plan = plan(
            &[(pool.clone(), baseline.clone())].into(),
            &[Edit::Delete { key: entry.clone() }],
        );
        assert!(plan.irreversible.is_empty(), "{:?}", plan.irreversible);
        let Change::Create(fields) = &plan.operations[0].inverse else {
            panic!("a create")
        };
        for name in ["address", "monitor", "priority-group", "ratio"] {
            assert!(fields.contains_key(name), "{name}");
        }
        for name in ["app-service", "metadata", "profiles", "session"] {
            assert!(!fields.contains_key(name), "{name}");
        }

        let mut gone = baseline.clone();
        gone.parts.retain(|_, part| part.key != entry);
        let undo = Edit::Add {
            key: entry,
            fields: fields.clone(),
        };
        let undo = bigip_planner::plan(&[(pool.clone(), gone)].into(), &[undo]);
        assert_eq!(undo.blockers, []);
        for op in &undo.operations {
            bigip_adaptor::content::content()
                .check_operation(op)
                .unwrap();
        }
    }
}
