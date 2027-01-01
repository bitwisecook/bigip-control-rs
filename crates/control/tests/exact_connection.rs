// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use bigip_control::{
    Call, Class, DeviceIdentity, Problem,
    stats::tmsh::{
        TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpTuple, TmshSamples,
    },
    transport::{TmshCarrier, TmshReply, TmshRequest},
};

const MEMBERS: &str = "list /cm device recursive self-device base-mac";
const VERSION: &str = "show sys version";
const MAC: &str = "02:00:00:00:00:01";
const PEER_MAC: &str = "02:00:00:00:00:02";
const QUERY: &str = "show sys connection cs-client-addr 192.0.2.1%0 cs-client-port 51000 cs-server-addr 192.0.2.2%0 cs-server-port 443 protocol tcp";
const QUERY_V6: &str = "show sys connection cs-client-addr 2001:db8::1%12 cs-client-port 51000 cs-server-addr 2001:db8::2%12 cs-server-port 443 protocol tcp";
const EMPTY: &str = "Sys::Connections\nTotal records returned: 0\n";
const ROW: &str =
    "192.0.2.1:51000 192.0.2.2:443 198.51.100.10:62000 198.51.100.20:8443 tcp 6 (tmm: 1) none";
const NO_BACKEND: &str =
    "192.0.2.1:51000 192.0.2.2%0:443 any6.any any6.any tcp 0 (slot/tmm: 1/2) none none";

#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<VecDeque<(String, TmshReply)>>>);

impl Recorded {
    fn push(&self, command: &str, body: impl Into<String>) {
        self.0.lock().unwrap().push_back((
            command.into(),
            TmshReply {
                stdout: body.into(),
                stderr: String::new(),
                exit: Some(0),
            },
        ));
    }

    fn member(&self, mac: &str, build: &str) {
        self.push(
            MEMBERS,
            format!("cm device /Common/local {{\n    base-mac {mac}\n    self-device true\n}}\n"),
        );
        self.push(
            VERSION,
            format!("Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    {build}\n"),
        );
    }

    fn done(&self) {
        assert_eq!(self.0.lock().unwrap().len(), 0, "required read was skipped");
    }
}

impl TmshCarrier for Recorded {
    fn protects_replies(&self) -> bool {
        true
    }

    fn run(&self, _: &Call, _: &TmshRequest) -> Result<TmshReply, Problem> {
        panic!("exact connection evidence must use the read carrier");
    }

    fn run_read(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let (command, reply) = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected native read");
        assert_eq!(request.command.as_deref(), Some(command.as_str()));
        assert!(request.input.is_none() && !request.secret);
        Ok(reply)
    }
}

fn expected() -> DeviceIdentity {
    DeviceIdentity {
        member: format!("baseMac:{MAC}"),
        version: "21.1.0.4".into(),
        build: "0.0.3".into(),
    }
}

fn tuple() -> TcpTuple {
    TcpTuple::from_sockets(
        "192.0.2.1:51000".parse().unwrap(),
        "192.0.2.2:443".parse().unwrap(),
        0,
    )
    .unwrap()
}

fn reply(rows: &[&str]) -> String {
    format!(
        "Sys::Connections\n{}\nTotal records returned: {}\n",
        rows.join("\n"),
        rows.len()
    )
}

#[test]
fn the_exact_ipv4_lookup_preserves_both_legs_and_brackets_member_identity() {
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    carrier.push(QUERY, reply(&[ROW]));
    carrier.member(MAC, "0.0.3");
    let sample = TmshSamples::pinned(carrier.clone(), expected())
        .exact_tcp_connection(&Call::new(), tuple())
        .unwrap();
    assert_eq!(sample.device, expected());
    assert_eq!(sample.query, tuple());
    let TcpMatch::Unique(row) = sample.result else {
        panic!("expected exactly one row")
    };
    assert_eq!(row.client_side.client, "192.0.2.1:51000".parse().unwrap());
    assert_eq!(row.client_side.listener, "192.0.2.2:443".parse().unwrap());
    assert_eq!(
        row.translated_source,
        Some("198.51.100.10:62000".parse().unwrap())
    );
    assert_eq!(row.origin, Some("198.51.100.20:8443".parse().unwrap()));
    carrier.done();
}

#[test]
fn the_exact_ipv6_lookup_preserves_the_explicit_route_domain() {
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    carrier.push(QUERY_V6, reply(&[
        "2001:db8::1%12.51000 2001:db8::2%12.443 2001:db8:1::1%25.51000 2001:db8:1::2%25.8443 tcp 5 (slot/tmm: 1/3) none",
    ]));
    carrier.member(MAC, "0.0.3");
    let query = TcpTuple::from_sockets(
        "[2001:db8::1]:51000".parse().unwrap(),
        "[2001:db8::2]:443".parse().unwrap(),
        12,
    )
    .unwrap();
    let result = TmshSamples::pinned(carrier.clone(), expected())
        .exact_tcp_connection(&Call::new(), query)
        .unwrap()
        .result;
    let TcpMatch::Unique(row) = result else {
        panic!("expected one IPv6 row")
    };
    assert_eq!(row.client_side, query);
    assert_eq!(row.origin.unwrap().address.route_domain, Some(25));
    carrier.done();
}

#[test]
fn zero_rows_and_ambiguous_rows_are_distinct_from_an_undecided_server_leg() {
    for (response, expected_match) in [
        (EMPTY.to_owned(), TcpMatch::Absent),
        (reply(&[ROW, ROW]), TcpMatch::Ambiguous { count: 2 }),
        (
            reply(&[NO_BACKEND]),
            TcpMatch::Unique(bigip_control::stats::tmsh::TcpConnection {
                client_side: TcpTuple {
                    client: "192.0.2.1:51000".parse().unwrap(),
                    listener: "192.0.2.2%0:443".parse().unwrap(),
                },
                translated_source: None,
                origin: None,
            }),
        ),
    ] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        carrier.push(QUERY, response);
        carrier.member(MAC, "0.0.3");
        let sample = TmshSamples::pinned(carrier.clone(), expected())
            .exact_tcp_connection(&Call::new(), tuple())
            .unwrap();
        assert_eq!(sample.result, expected_match);
        carrier.done();
    }
}

#[test]
fn incomplete_malformed_broadened_and_excessive_replies_hold() {
    for response in [
        format!("Sys::Connections\n{ROW}\n"),
        format!("Sys::Connections\n{ROW}\nTotal records returned: 0\n"),
        format!("Sys::Connections\n{ROW}\nTotal records returned: 2\n"),
        format!("{EMPTY}read truncated\n"),
        EMPTY.replace("Sys::Connections", "Sys::Persistent Connections"),
        reply(&[&ROW.replace(":51000", ":51001")]),
        reply(&[&ROW.replace("192.0.2.2:443", "192.0.2.3:443")]),
        reply(&[&ROW.replace("192.0.2.1:51000", "192.0.2.1%12:51000")]),
        reply(&[&ROW.replace("192.0.2.2:443", "192.0.2.2:8443")]),
        reply(&[&ROW.replace("192.0.2.1:51000", "192.0.2.4:51000")]),
        reply(&[&ROW.replace(" tcp ", " udp ")]),
        reply(&[&ROW.replace("1) none", "1")]),
        reply(&[&ROW.replace("198.51.100.20:8443", "/other/198.51.100.20:8443")]),
        format!("{}{EMPTY}", " ".repeat(65_536)),
    ] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        carrier.push(QUERY, response);
        let problem = TmshSamples::pinned(carrier.clone(), expected())
            .exact_tcp_connection(&Call::new(), tuple())
            .unwrap_err();
        assert_eq!(problem.code, "bigip.stats.connection-reply");
        assert_eq!(problem.class, Class::Integrity);
        carrier.done();
    }
}

#[test]
fn changed_identity_and_unscoped_requests_hold_before_a_sample_is_released() {
    for (before, after) in [
        (Some(PEER_MAC), None),
        (None, Some((PEER_MAC, "0.0.3"))),
        (None, Some((MAC, "0.0.4"))),
    ] {
        let carrier = Recorded::default();
        carrier.member(before.unwrap_or(MAC), "0.0.3");
        if let Some((mac, build)) = after {
            carrier.push(QUERY, EMPTY);
            carrier.member(mac, build);
        }
        let problem = TmshSamples::pinned(carrier.clone(), expected())
            .exact_tcp_connection(&Call::new(), tuple())
            .unwrap_err();
        assert_eq!(problem.code, "bigip.device.identity-changed");
        carrier.done();
    }
    let carrier = Recorded::default();
    let sampler = TmshSamples::pinned(carrier.clone(), expected());
    for candidate in ["0.0.0.0%0:51000", "192.0.2.1%0:0", "192.0.2.1:51000"] {
        let query = TcpTuple {
            client: candidate.parse().unwrap(),
            ..tuple()
        };
        let problem = sampler
            .exact_tcp_connection(&Call::new(), query)
            .unwrap_err();
        assert_eq!(problem.class, Class::Invalid);
    }
    assert!(
        TcpTuple::from_sockets(
            "[fe80::1%2]:51000".parse().unwrap(),
            "[fe80::2%2]:443".parse().unwrap(),
            12
        )
        .is_err()
    );
    carrier.done();
}

#[test]
fn a_live_verified_socket_drives_the_listener_bound_query() {
    live_listener_attribution(false);
}

#[test]
fn a_live_verified_socket_refuses_ambiguous_attribution() {
    live_listener_attribution(true);
}

fn live_listener_attribution(ambiguous: bool) {
    use bigip_control::{
        tls::serving::attribute_listener,
        transport::https::{CaCertificates, handshake},
    };
    use rustls::pki_types::PrivateKeyDer;

    let leaf = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let roots = CaCertificates::from_pem(leaf.cert.pem()).unwrap();
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf.cert.der().clone()],
                PrivateKeyDer::Pkcs8(leaf.signing_key.serialize_der().into()),
            )
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let destination = listener.local_addr().unwrap();
    let (observed, server_tuple) = mpsc::channel();
    let server = listener_attribution_server(listener, config, observed, ambiguous);

    let observation = handshake::with_verified_connection(
        destination,
        "localhost",
        handshake::Sni::Send,
        &roots,
        Duration::from_secs(3),
        |live| -> Result<_, Problem> {
            live.write_all(b"Q").unwrap();
            live.flush().unwrap();
            let mut answer = [0];
            live.read_exact(&mut answer).unwrap();
            assert_eq!(answer, [b'R']);
            let (client, listener) = server_tuple
                .recv_timeout(live.remaining().unwrap())
                .unwrap();
            let query = TcpTuple::from_sockets(live.local_addr(), live.peer_addr(), 0).unwrap();
            let carrier = Recorded::default();
            let ip = listener.ip();
            let address = format!("/Common/{ip}%0");
            let scope = TcpListenerScope {
                virtual_address: address.clone(),
                ..listener_scope(TcpListenerOwnership::Floating(scope()))
            };
            let bound = || {
                carrier.push(
                    VIRTUAL,
                    format!(
                        "ltm virtual /Common/listener {{\n destination {address}:{}\n ip-protocol tcp\n mask 255.255.255.255\n}}",
                        listener.port()
                    ),
                );
                carrier.push(
                    &format!("cd / ; list ltm virtual-address {address} address mask spanning traffic-group"),
                    format!(
                        "ltm virtual-address {address} {{\n address {ip}%0\n mask 255.255.255.255\n spanning disabled\n traffic-group {GROUP}\n}}"
                    ),
                );
                ownership(&carrier, &[(LOCAL, "active"), (PEER, "standby")]);
            };
            carrier.member(MAC, "0.0.3");
            bound();
            let row = format!("{client} {listener} any6.any any6.any tcp 0 (tmm: 1) none");
            let rows = if ambiguous {
                vec![row.as_str(); 2]
            } else {
                vec![row.as_str()]
            };
            carrier.push(
                &format!(
                    "show sys connection cs-client-addr {}%0 cs-client-port {} cs-server-addr {}%0 cs-server-port {} protocol tcp",
                    client.ip(), client.port(), listener.ip(), listener.port(),
                ),
                reply(&rows),
            );
            bound();
            carrier.member(MAC, "0.0.3");
            let result =
                attribute_listener(&Call::new(), carrier.clone(), live, expected(), &scope, 0);
            carrier.done();
            let sample = result?;
            assert!(matches!(sample.result, TcpMatch::Unique(_)));
            assert_eq!(sample.query, query);
            // The verified session is still usable after the appliance read.
            live.write_all(b"Y").unwrap();
            live.flush().unwrap();
            Ok(sample)
        },
    );
    if ambiguous {
        assert!(matches!(
            observation,
            Err(handshake::InspectionError::Inspection(problem))
                if problem.code == "bigip.connection.evidence"
        ));
    } else {
        assert_eq!(observation.unwrap().1.device, expected());
    }
    server.join().unwrap();
}

fn listener_attribution_server(
    listener: TcpListener,
    config: Arc<rustls::ServerConfig>,
    observed: mpsc::Sender<(SocketAddr, SocketAddr)>,
    ambiguous: bool,
) -> std::thread::JoinHandle<()> {
    let destination = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (tcp, client) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
        observed.send((client, destination)).unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), tcp);
        let mut trigger = [0];
        tls.read_exact(&mut trigger).unwrap();
        assert_eq!(trigger, [b'Q']);
        tls.write_all(b"R").unwrap();
        tls.flush().unwrap();
        let mut confirmed = [0];
        if ambiguous {
            match tls.read(&mut confirmed) {
                Ok(0) => {}
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {}
                other => panic!("the rejected socket remained usable: {other:?}"),
            }
        } else {
            tls.read_exact(&mut confirmed).unwrap();
            assert_eq!(confirmed, [b'Y']);
        }
    })
}

const GROUP: &str = "/Common/test-traffic-group";
const LOCAL: &str = "/Common/local";
const PEER: &str = "/Common/peer";

fn scope() -> TcpOwnerScope {
    TcpOwnerScope {
        group: GROUP.into(),
        local: LOCAL.into(),
        members: [LOCAL.into(), PEER.into()].into(),
    }
}

fn ownership(carrier: &Recorded, members: &[(&str, &str)]) {
    use std::fmt::Write as _;

    let mut body = String::new();
    for (name, state) in members {
        writeln!(
            body,
            "cm traffic-group {GROUP}:{name} {{\n device-name {name}\n failover-state {state}\n traffic-group {GROUP}\n}}"
        )
        .unwrap();
    }
    carrier.push(
        &format!(
            "cd / ; show cm traffic-group {} field-fmt",
            bigip_conf_tree::objects::quote(GROUP)
        ),
        body,
    );
}

#[test]
fn same_physical_owner_brackets_tuple_results() {
    for rows in [&[][..], &[ROW], &[ROW, ROW]] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        ownership(&carrier, &[(LOCAL, "active"), (PEER, "standby")]);
        carrier.push(QUERY, reply(rows));
        ownership(&carrier, &[(PEER, "standby"), (LOCAL, "active")]);
        carrier.member(MAC, "0.0.3");
        let sample = TmshSamples::pinned(carrier.clone(), expected())
            .owned_tcp_connection(&Call::new(), tuple(), &scope())
            .unwrap();
        match rows.len() {
            0 => assert_eq!(sample.result, TcpMatch::Absent),
            1 => assert!(matches!(sample.result, TcpMatch::Unique(_))),
            count => assert_eq!(sample.result, TcpMatch::Ambiguous { count }),
        }
        carrier.done();
    }
}

#[test]
fn unproved_owner_or_incomplete_peers_stop_before_tuple_read() {
    for members in [
        &[(LOCAL, "standby"), (PEER, "active")][..],
        &[(LOCAL, "active"), (PEER, "active")],
        &[(LOCAL, "active"), (PEER, "unknown")],
        &[(LOCAL, "active")],
    ] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        ownership(&carrier, members);
        let err = TmshSamples::pinned(carrier.clone(), expected())
            .owned_tcp_connection(&Call::new(), tuple(), &scope())
            .unwrap_err();
        assert_eq!(err.class, Class::Stale);
        carrier.done();
    }
}

#[test]
fn transfer_or_changed_physical_member_invalidates_a_returned_row() {
    for changed_member in [false, true] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        ownership(&carrier, &[(LOCAL, "active"), (PEER, "standby")]);
        carrier.push(QUERY, reply(&[ROW]));
        let members = if changed_member {
            [(LOCAL, "active"), (PEER, "standby")]
        } else {
            [(LOCAL, "standby"), (PEER, "active")]
        };
        ownership(&carrier, &members);
        if changed_member {
            carrier.member(PEER_MAC, "0.0.3");
        }
        let err = TmshSamples::pinned(carrier.clone(), expected())
            .owned_tcp_connection(&Call::new(), tuple(), &scope())
            .unwrap_err();
        assert_eq!(
            err.class,
            if changed_member {
                Class::Integrity
            } else {
                Class::Stale
            }
        );
        carrier.done();
    }
}

#[test]
fn reviewed_cm_name_must_belong_to_the_pinned_physical_member() {
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    let err = TmshSamples::pinned(carrier.clone(), expected())
        .owned_tcp_connection(
            &Call::new(),
            tuple(),
            &TcpOwnerScope {
                local: PEER.into(),
                ..scope()
            },
        )
        .unwrap_err();
    assert_eq!(err.class, Class::Integrity);
    carrier.done();
}

#[test]
fn invalid_and_local_only_groups_refuse_before_native_dispatch() {
    for group in ["unqualified", "/Common/traffic-group-local-only"] {
        let carrier = Recorded::default();
        let err = TmshSamples::pinned(carrier.clone(), expected())
            .owned_tcp_connection(
                &Call::new(),
                tuple(),
                &TcpOwnerScope {
                    group: group.into(),
                    ..scope()
                },
            )
            .unwrap_err();
        assert_eq!(err.class, Class::Invalid);
        carrier.done();
    }
}

const LOCAL_ONLY: &str = "/Common/traffic-group-local-only";
const VIRTUAL: &str = "cd / ; list ltm virtual /Common/listener destination ip-protocol mask";
const ADDRESS: &str =
    "cd / ; list ltm virtual-address /Common/192.0.2.2 address mask spanning traffic-group";
const PARTITION: &str = "cd / ; list auth partition Common default-route-domain";
const VIRTUAL_REPLY: &str = "ltm virtual Common/listener {
 destination /Common/192.0.2.2:443
 ip-protocol tcp
 mask 255.255.255.255
}";

fn address_reply(group: &str) -> String {
    format!(
        "ltm virtual-address /Common/192.0.2.2 {{\n address 192.0.2.2\n mask 255.255.255.255\n spanning disabled\n traffic-group {group}\n}}"
    )
}

fn listener_scope(ownership: TcpListenerOwnership) -> TcpListenerScope {
    TcpListenerScope {
        virtual_server: "/Common/listener".into(),
        virtual_address: "/Common/192.0.2.2".into(),
        ownership,
    }
}

fn binding(carrier: &Recorded, group: &str, domain: u32) {
    carrier.push(VIRTUAL, VIRTUAL_REPLY);
    carrier.push(ADDRESS, address_reply(group));
    carrier.push(
        PARTITION,
        format!("auth partition Common {{\n default-route-domain {domain}\n}}"),
    );
}

#[test]
fn scoped_listener_read_proves_local_only_and_floating_bindings() {
    for mode in [
        TcpListenerOwnership::LocalOnly,
        TcpListenerOwnership::Floating(scope()),
    ] {
        let carrier = Recorded::default();
        let confirm = || {
            if mode == TcpListenerOwnership::LocalOnly {
                binding(&carrier, LOCAL_ONLY, 0);
            } else {
                binding(&carrier, GROUP, 0);
                ownership(&carrier, &[(LOCAL, "active"), (PEER, "standby")]);
            }
        };
        carrier.member(MAC, "0.0.3");
        confirm();
        carrier.push(QUERY, reply(&[ROW]));
        confirm();
        carrier.member(MAC, "0.0.3");
        let sample = TmshSamples::pinned(carrier.clone(), expected())
            .listener_tcp_connection(&Call::new(), tuple(), &listener_scope(mode))
            .unwrap();
        assert_eq!(sample.device, expected());
        assert!(matches!(sample.result, TcpMatch::Unique(_)));
        carrier.done();
    }
}

#[test]
fn listener_preflight_denies_unrelated_or_ambiguous_virtual_configuration() {
    for server in [
        VIRTUAL_REPLY.replace("/Common/192.0.2.2:443", "/Other/192.0.2.2:443"),
        VIRTUAL_REPLY.replace(":443", ":8443"),
        VIRTUAL_REPLY.replace("ip-protocol tcp", "ip-protocol udp"),
        VIRTUAL_REPLY.replace("255.255.255.255", "255.255.255.0"),
        VIRTUAL_REPLY.replace("ip-protocol tcp", "ip-protocol tcp\n ip-protocol tcp"),
        VIRTUAL_REPLY.replace("Common/listener", "Other/listener"),
        format!("{VIRTUAL_REPLY}\n{VIRTUAL_REPLY}"),
    ] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        carrier.push(VIRTUAL, server);
        let err = TmshSamples::pinned(carrier.clone(), expected())
            .listener_tcp_connection(
                &Call::new(),
                tuple(),
                &listener_scope(TcpListenerOwnership::LocalOnly),
            )
            .unwrap_err();
        assert_eq!(err.class, Class::Stale);
        carrier.done();
    }
}

#[test]
fn local_receipts_withhold_the_sample_after_binding_or_route_domain_drift() {
    for address in [
        address_reply(GROUP),
        address_reply(LOCAL_ONLY).replace("spanning disabled", "spanning enabled"),
        address_reply(LOCAL_ONLY).replace("address 192.0.2.2", "address 192.0.2.8"),
        address_reply(LOCAL_ONLY).replace("/Common/192.0.2.2", "/Other/192.0.2.2"),
        address_reply(LOCAL_ONLY).replace("traffic-group", "unknown-group"),
        address_reply(LOCAL_ONLY).replace("192.0.2.2\n", "192.0.2.2%12\n"),
    ] {
        let carrier = Recorded::default();
        carrier.member(MAC, "0.0.3");
        binding(&carrier, LOCAL_ONLY, 0);
        carrier.push(QUERY, reply(&[ROW]));
        carrier.push(VIRTUAL, VIRTUAL_REPLY);
        carrier.push(ADDRESS, address);
        let err = TmshSamples::pinned(carrier.clone(), expected())
            .listener_tcp_connection(
                &Call::new(),
                tuple(),
                &listener_scope(TcpListenerOwnership::LocalOnly),
            )
            .unwrap_err();
        assert_eq!(err.class, Class::Stale);
        carrier.done();
    }
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    binding(&carrier, LOCAL_ONLY, 0);
    carrier.push(QUERY, reply(&[ROW]));
    binding(&carrier, LOCAL_ONLY, 12);
    let err = TmshSamples::pinned(carrier.clone(), expected())
        .listener_tcp_connection(
            &Call::new(),
            tuple(),
            &listener_scope(TcpListenerOwnership::LocalOnly),
        )
        .unwrap_err();
    assert_eq!(err.class, Class::Stale);
    carrier.done();
}

#[test]
fn implicit_listener_domain_uses_the_confirmed_nonzero_default() {
    let query = TcpTuple::from_sockets(
        "192.0.2.1:51000".parse().unwrap(),
        "192.0.2.2:443".parse().unwrap(),
        12,
    )
    .unwrap();
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    binding(&carrier, LOCAL_ONLY, 12);
    carrier.push(&QUERY.replace("%0", "%12"), EMPTY);
    binding(&carrier, LOCAL_ONLY, 12);
    carrier.member(MAC, "0.0.3");
    let sample = TmshSamples::pinned(carrier.clone(), expected())
        .listener_tcp_connection(
            &Call::new(),
            query,
            &listener_scope(TcpListenerOwnership::LocalOnly),
        )
        .unwrap();
    assert_eq!(sample.result, TcpMatch::Absent);
    carrier.done();
}

#[test]
fn literal_ipv6_with_an_explicit_domain_needs_no_partition_default() {
    let query = TcpTuple::from_sockets(
        "[2001:db8::1]:51000".parse().unwrap(),
        "[2001:db8::2]:443".parse().unwrap(),
        12,
    )
    .unwrap();
    let scope = TcpListenerScope {
        virtual_address: "/Common/2001:db8::2%12".into(),
        ..listener_scope(TcpListenerOwnership::LocalOnly)
    };
    let carrier = Recorded::default();
    carrier.member(MAC, "0.0.3");
    let binding = || {
        carrier.push(VIRTUAL, "ltm virtual /Common/listener {\n destination /Common/2001:db8::2%12.443\n ip-protocol tcp\n mask ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff\n}");
        carrier.push(
            "cd / ; list ltm virtual-address /Common/2001:db8::2%12 address mask spanning traffic-group",
            format!("ltm virtual-address /Common/2001:db8::2%12 {{\n address 2001:db8::2%12\n mask ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff\n spanning disabled\n traffic-group {LOCAL_ONLY}\n}}"),
        );
    };
    binding();
    carrier.push(QUERY_V6, EMPTY);
    binding();
    carrier.member(MAC, "0.0.3");
    let sample = TmshSamples::pinned(carrier.clone(), expected())
        .listener_tcp_connection(&Call::new(), query, &scope)
        .unwrap();
    assert_eq!(sample.result, TcpMatch::Absent);
    carrier.done();
}
