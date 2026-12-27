# SPDX-License-Identifier: MIT

"""Inspect configured BIG-IP DNS monitor fields in an offline fixture."""

from argparse import ArgumentParser
import json
from pathlib import Path

from bigip_control import Adaptor, Connection, FieldState, Observation, RestDriver, View
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model import gtm
from bigip_control.transport.fixture import FixtureDevice


class MonitorDefinitions:
    name = "fixture"

    def __init__(self, definitions):
        self.definitions = definitions

    def observe(self, keys):
        for key in keys:
            definition = self.definitions[key.kind]
            assert key.name == definition["name"]
            record = Observation(key, source=self.name, complete=False)
            for name, value in definition["fields"].items():
                record.set(name, FieldState.explicit(value))
            for name in definition.get("unread", ()):
                record.set(name, FieldState.unread("not part of this fixture read"))
            yield record


def inspect_http(view: View, name: str) -> None:
    http = view.get(gtm.MonitorHttp, name)
    assert http is not None
    assert (http.recv_status_code, http.probe_timeout) == ("200", 3)
    print(f"HTTP: expected status {http.recv_status_code}; probe timeout {http.probe_timeout}")
    try:
        _ = http.send
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-readable"
        print(f"HTTP request: {error.code}")
    else:
        raise AssertionError("an unread field cannot give a typed value")


def inspect_https(view: View, name: str) -> None:
    https = view.get(gtm.MonitorHttps, name)
    assert https is not None
    assert (https.sni_server_name, https.recv_status_code) == ("health.example.test", "204")
    print(f"HTTPS: SNI {https.sni_server_name}; expected status {https.recv_status_code}")


def inspect_tcp(view: View, name: str) -> None:
    tcp = view.get(gtm.MonitorTcp, name)
    assert tcp is not None
    assert (tcp.interval, tcp.timeout) == (5, 16)
    print(f"TCP: interval {tcp.interval}; timeout {tcp.timeout}")
    try:
        _ = tcp.probe_timeout
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"TCP probe timeout: {error.code}")
    else:
        raise AssertionError("an omitted field cannot give a typed value")


def inspect_half_open(view: View, name: str) -> None:
    half_open = view.get(gtm.MonitorTcpHalfOpen, name)
    assert half_open is not None
    assert (half_open.probe_attempts, half_open.probe_interval) == (2, 4)
    print(f"TCP half-open: attempts {half_open.probe_attempts}; probe interval {half_open.probe_interval}")


def inspect_udp(view: View, name: str) -> None:
    udp = view.get(gtm.MonitorUdp, name)
    assert udp is not None
    assert (udp.send, udp.recv, udp.probe_timeout) == ("status", "ready", 6)
    print(f"UDP: send {udp.send}; expect {udp.recv}; probe timeout {udp.probe_timeout}")


def inspect_ftp(view: View, name: str) -> None:
    ftp = view.get(gtm.MonitorFtp, name)
    assert ftp is not None
    assert (ftp.filename, ftp.mode) == ("/checks/ready.txt", "passive")
    print(f"FTP: file {ftp.filename}; mode {ftp.mode}")


def inspect_imap(view: View, name: str) -> None:
    imap = view.get(gtm.MonitorImap, name)
    assert imap is not None
    assert (imap.folder, imap.probe_timeout) == ("INBOX", 6)
    print(f"IMAP: folder {imap.folder}; probe timeout {imap.probe_timeout}")


def inspect_ldap(view: View, name: str) -> None:
    ldap = view.get(gtm.MonitorLdap, name)
    assert ldap is not None
    assert (ldap.base, ldap.filter) == ("dc=example,dc=test", "(objectClass=person)")
    assert ldap.chase_referrals is False
    print(f"LDAP: base {ldap.base}; filter {ldap.filter}; chase referrals {ldap.chase_referrals}")


def inspect_nntp(view: View, name: str) -> None:
    nntp = view.get(gtm.MonitorNntp, name)
    assert nntp is not None
    assert (nntp.newsgroup, nntp.interval) == ("example.status", 15)
    print(f"NNTP: newsgroup {nntp.newsgroup}; interval {nntp.interval}")


def inspect_pop3(view: View, name: str) -> None:
    pop3 = view.get(gtm.MonitorPop3, name)
    assert pop3 is not None
    assert (pop3.destination, pop3.probe_timeout) == ("192.0.2.34:110", 4)
    print(f"POP3: destination {pop3.destination}; probe timeout {pop3.probe_timeout}")


def inspect_sip(view: View, name: str) -> None:
    sip = view.get(gtm.MonitorSip, name)
    assert sip is not None
    assert (sip.request, sip.headers) == ("OPTIONS", "Max-Forwards: 1")
    print(f"SIP: request {sip.request}; headers {sip.headers}")


def inspect_smtp(view: View, name: str) -> None:
    smtp = view.get(gtm.MonitorSmtp, name)
    assert smtp is not None
    assert (smtp.domain, smtp.probe_timeout) == ("health.example.test", 5)
    print(f"SMTP: domain {smtp.domain}; probe timeout {smtp.probe_timeout}")


def inspect_soap(view: View, name: str) -> None:
    soap = view.get(gtm.MonitorSoap, name)
    assert soap is not None
    assert (soap.namespace, soap.method) == ("urn:example:health", "CheckStatus")
    assert soap.expect_fault is False
    print(f"SOAP: namespace {soap.namespace}; method {soap.method}; expect fault {soap.expect_fault}")


def main() -> None:
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--application-probes", action="store_true",
                        help="read FTP, mail, directory, news, SIP and SOAP monitor settings")
    args = parser.parse_args()

    path = Path(__file__).with_name("gtm-monitor-fields.json")
    definitions = json.loads(path.read_text(encoding="utf-8"))
    example = (
        (gtm.MonitorHttp, inspect_http),
        (gtm.MonitorHttps, inspect_https),
        (gtm.MonitorTcp, inspect_tcp),
        (gtm.MonitorTcpHalfOpen, inspect_half_open),
        (gtm.MonitorUdp, inspect_udp),
    )
    if args.application_probes:
        example = (
            (gtm.MonitorFtp, inspect_ftp),
            (gtm.MonitorImap, inspect_imap),
            (gtm.MonitorLdap, inspect_ldap),
            (gtm.MonitorNntp, inspect_nntp),
            (gtm.MonitorPop3, inspect_pop3),
            (gtm.MonitorSip, inspect_sip),
            (gtm.MonitorSmtp, inspect_smtp),
            (gtm.MonitorSoap, inspect_soap),
        )
    fixture = FixtureDevice.with_pool("/Common/unused", [("/Common/backend:80", 1)])
    with Adaptor.open({"dns": RestDriver(Connection.exchange(fixture))}) as adaptor:
        adaptor.add_source("dns", MonitorDefinitions(definitions))
        device = adaptor.device("dns")
        keys = [device.key(kind, definitions[kind.KIND]["name"]) for kind, _ in example]
        view = device.load(keys=keys)
        for (_, inspect), key in zip(example, keys, strict=True):
            inspect(view, key.name)
        assert not fixture.log
    print("Device requests: 0")


if __name__ == "__main__":
    main()
