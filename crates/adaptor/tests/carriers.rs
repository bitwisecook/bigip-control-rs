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
use bigip_call::Call;
use bigip_driver_rest::RestDriver;
use bigip_object::Presence;
use bigip_transport_file::Bytes;
use bigip_transport_shell_over_rest::ShellOverRest;
use support::ssh::{Login, serve};
use support::{Case, Device, cases};

fn view(case: &Case, bound: &Bound) -> View {
    load(&Call::new(), "east-a", bound, &Read::from(&case.keys)).unwrap()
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
                assert!(
                    r.same_facts(o),
                    "{}: {carrier}: {key}\nrest {r:#?}\n{carrier} {o:#?}",
                    case.name
                );
            }
            assert!(other.same_facts(&rest), "{}: {carrier}", case.name);
        }
    }
}
