# SPDX-License-Identifier: MIT

"""Inspect configured BIG-IP DNS monitor fields in an offline fixture."""

from argparse import ArgumentParser
import json
from pathlib import Path

from bigip_control import Adaptor, Connection, FieldState, Observation, RestDriver, View
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model import gtm
from bigip_control.transport.fixture import FixtureDevice


# A source gives observations to the adaptor. This one takes them from a JSON file.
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
            # Mark a field that the source knows about, but did not read.
            for name in definition.get("unread", ()):
                record.set(name, FieldState.unread("not part of this fixture read"))
            # A field can have blocks with a name, such as the variables of an external monitor.
            for field, blocks in definition.get("blocks", {}).items():
                for name, values in blocks.items():
                    block = Observation(key.part(f"{key.kind}/{field}", name), source=self.name)
                    for setting, value in values.items():
                        block.set(setting, FieldState.explicit(value))
                    record.add_block(field, block)
            yield record


def inspect_http(view: View, name: str) -> None:
    # An unread field gives an error. The program never gets a wrong default value.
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
    # The monitor sends this server name in the TLS handshake.
    https = view.get(gtm.MonitorHttps, name)
    assert https is not None
    assert (https.sni_server_name, https.recv_status_code) == ("health.example.test", "204")
    print(f"HTTPS: SNI {https.sni_server_name}; expected status {https.recv_status_code}")


def inspect_tcp(view: View, name: str) -> None:
    # The source does not have the last field at all, so its error has another code.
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
    # This monitor sends a SYN and waits for the SYN-ACK. It does not complete the connection.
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
    assert (str(pop3.destination), pop3.probe_timeout) == ("192.0.2.34:110", 4)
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


def inspect_mssql(view: View, name: str) -> None:
    # The database monitors send a query and look for a text in the result.
    mssql = view.get(gtm.MonitorMssql, name)
    assert mssql is not None
    assert (mssql.database, mssql.send, mssql.recv) == ("health_sql", "SELECT 1", "1")
    print(f"MSSQL: database {mssql.database}; query {mssql.send}; expected text {mssql.recv}")


def inspect_mysql(view: View, name: str) -> None:
    mysql = view.get(gtm.MonitorMysql, name)
    assert mysql is not None
    assert (mysql.database, mysql.send, mysql.recv_row) == ("health_mysql", "SELECT 2", "1")
    print(f"MySQL: database {mysql.database}; query {mysql.send}; receive row {mysql.recv_row}")


def inspect_oracle(view: View, name: str) -> None:
    oracle = view.get(gtm.MonitorOracle, name)
    assert oracle is not None
    assert (oracle.database, oracle.recv_column, oracle.probe_timeout) == ("health_oracle", "1", 7)
    print(f"Oracle: database {oracle.database}; receive column {oracle.recv_column}; "
          f"probe timeout {oracle.probe_timeout}")


def inspect_postgresql(view: View, name: str) -> None:
    postgresql = view.get(gtm.MonitorPostgresql, name)
    assert postgresql is not None
    assert (postgresql.database, postgresql.recv_row, postgresql.recv_column) == ("health_pg", "2", "1")
    print(f"PostgreSQL: database {postgresql.database}; receive row {postgresql.recv_row}; "
          f"receive column {postgresql.recv_column}")


def inspect_gateway_icmp(view: View, name: str) -> None:
    icmp = view.get(gtm.MonitorGatewayIcmp, name)
    assert icmp is not None
    assert (str(icmp.destination), icmp.probe_attempts, icmp.probe_interval) == ("192.0.2.41:0", 3, 4)
    print(f"Gateway ICMP: destination {icmp.destination}; attempts {icmp.probe_attempts}; "
          f"probe interval {icmp.probe_interval}")


def inspect_gtp(view: View, name: str) -> None:
    gtp = view.get(gtm.MonitorGtp, name)
    assert gtp is not None
    assert (gtp.protocol_version, gtp.probe_interval, gtp.probe_timeout) == (1, 5, 8)
    print(f"GTP: version {gtp.protocol_version}; probe interval {gtp.probe_interval}; "
          f"probe timeout {gtp.probe_timeout}")


def inspect_snmp(view: View, name: str) -> None:
    snmp = view.get(gtm.MonitorSnmp, name)
    assert snmp is not None
    assert (snmp.port, snmp.probe_attempts, snmp.probe_timeout) == (161, 2, 7)
    print(f"SNMP: port {snmp.port}; attempts {snmp.probe_attempts}; probe timeout {snmp.probe_timeout}")


def inspect_snmp_link(view: View, name: str) -> None:
    snmp_link = view.get(gtm.MonitorSnmpLink, name)
    assert snmp_link is not None
    assert (str(snmp_link.destination), snmp_link.probe_attempts, snmp_link.probe_interval) == ("192.0.2.44:161", 4, 6)
    print(f"SNMP Link: destination {snmp_link.destination}; attempts {snmp_link.probe_attempts}; "
          f"probe interval {snmp_link.probe_interval}")


def inspect_bigip(view: View, name: str) -> None:
    bigip = view.get(gtm.MonitorBigip, name)
    assert bigip is not None
    assert bigip.aggregate_dynamic_ratios is gtm.MonitorBigipAggregateDynamicRatios.SUM_MEMBERS
    assert (str(bigip.destination), bigip.interval) == ("192.0.2.55:0", 8)
    print(f"BIG-IP: policy {bigip.aggregate_dynamic_ratios}; destination {bigip.destination}; "
          f"interval {bigip.interval}")


def inspect_bigip_link(view: View, name: str) -> None:
    bigip_link = view.get(gtm.MonitorBigipLink, name)
    assert bigip_link is not None
    assert (str(bigip_link.destination), bigip_link.interval, bigip_link.timeout) == ("192.0.2.56:0", 9, 27)
    print(f"BIG-IP Link: destination {bigip_link.destination}; interval {bigip_link.interval}; "
          f"timeout {bigip_link.timeout}")


def inspect_external(view: View, name: str) -> None:
    # The next two monitors run a program or a script from a file on the device.
    external = view.get(gtm.MonitorExternal, name)
    assert external is not None
    assert (external.args, external.probe_timeout) == ("verify-only", 10)
    # The monitor gives its variables to the program. Each one is an object with a name.
    status = external.user_defined["STATUS"]
    assert status.value == "ready"
    print(f"External: arguments {external.args}; variable {status.name}={status.value}; "
          f"probe timeout {external.probe_timeout}")


def inspect_scripted(view: View, name: str) -> None:
    scripted = view.get(gtm.MonitorScripted, name)
    assert scripted is not None
    assert (scripted.filename, scripted.probe_timeout) == ("/checks/ready", 11)
    print(f"Scripted: file {scripted.filename}; probe timeout {scripted.probe_timeout}")


def inspect_radius(view: View, name: str) -> None:
    radius = view.get(gtm.MonitorRadius, name)
    assert radius is not None
    assert (str(radius.destination), radius.probe_timeout) == ("192.0.2.60:1812", 12)
    print(f"RADIUS: destination {radius.destination}; probe timeout {radius.probe_timeout}")


def inspect_radius_accounting(view: View, name: str) -> None:
    accounting = view.get(gtm.MonitorRadiusAccounting, name)
    assert accounting is not None
    assert accounting.check_until_up is True and accounting.time_until_up == 7
    assert accounting.manual_resume is False
    print(f"RADIUS Accounting: check until up {accounting.check_until_up}; "
          f"time until up {accounting.time_until_up}; manual resume {accounting.manual_resume}")


def inspect_wap(view: View, name: str) -> None:
    wap = view.get(gtm.MonitorWap, name)
    assert wap is not None
    assert (wap.server_id, wap.session_id) == ("health-server", "health-session")
    assert wap.accounting_node == "accounting.example.test"
    print(f"WAP: server {wap.server_id}; session {wap.session_id}; accounting node {wap.accounting_node}")


def inspect_wmi(view: View, name: str) -> None:
    wmi = view.get(gtm.MonitorWmi, name)
    assert wmi is not None
    assert (wmi.url, wmi.post, wmi.probe_timeout) == ("https://metrics.example.test/check", "site=example", 13)
    print(f"WMI: URL {wmi.url}; post text {wmi.post}; probe timeout {wmi.probe_timeout}")


def inspect_firepass(view: View, name: str) -> None:
    firepass = view.get(gtm.MonitorFirepass, name)
    assert firepass is not None
    assert (firepass.concurrency_limit, firepass.max_load_average) == (12, "2.5")
    assert firepass.probe_timeout == 8
    print(f"Firepass: concurrency limit {firepass.concurrency_limit}; "
          f"max load average {firepass.max_load_average}; probe timeout {firepass.probe_timeout}")


def inspect_real_server(view: View, name: str) -> None:
    real_server = view.get(gtm.MonitorRealServer, name)
    assert real_server is not None
    assert (real_server.agent, real_server.metrics) == ("agent.example.test", "health")
    assert str(real_server.destination) == "192.0.2.75:80"
    print(f"RealServer: agent {real_server.agent}; metrics {real_server.metrics}; "
          f"destination {real_server.destination}")


def main() -> None:
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--application-probes", action="store_true",
                        help="read FTP, mail, directory, news, SIP and SOAP monitor settings")
    parser.add_argument("monitor", nargs="*", help="read only the given monitor kinds, such as mssql or gtp")
    args = parser.parse_args()
    if args.application_probes and args.monitor:
        parser.error("choose either --application-probes or individual monitor kinds")

    path = Path(__file__).with_name("gtm-monitor-fields.json")
    definitions = json.loads(path.read_text(encoding="utf-8"))
    # Each kind of monitor has its own class, and its own function in this example.
    original = (
        (gtm.MonitorHttp, inspect_http),
        (gtm.MonitorHttps, inspect_https),
        (gtm.MonitorTcp, inspect_tcp),
        (gtm.MonitorTcpHalfOpen, inspect_half_open),
        (gtm.MonitorUdp, inspect_udp),
    )
    application = (
        (gtm.MonitorFtp, inspect_ftp),
        (gtm.MonitorImap, inspect_imap),
        (gtm.MonitorLdap, inspect_ldap),
        (gtm.MonitorNntp, inspect_nntp),
        (gtm.MonitorPop3, inspect_pop3),
        (gtm.MonitorSip, inspect_sip),
        (gtm.MonitorSmtp, inspect_smtp),
        (gtm.MonitorSoap, inspect_soap),
    )
    additional = (
        (gtm.MonitorMssql, inspect_mssql),
        (gtm.MonitorMysql, inspect_mysql),
        (gtm.MonitorOracle, inspect_oracle),
        (gtm.MonitorPostgresql, inspect_postgresql),
        (gtm.MonitorGatewayIcmp, inspect_gateway_icmp),
        (gtm.MonitorGtp, inspect_gtp),
        (gtm.MonitorSnmp, inspect_snmp),
        (gtm.MonitorSnmpLink, inspect_snmp_link),
        (gtm.MonitorBigip, inspect_bigip),
        (gtm.MonitorBigipLink, inspect_bigip_link),
        (gtm.MonitorExternal, inspect_external),
        (gtm.MonitorScripted, inspect_scripted),
        (gtm.MonitorRadius, inspect_radius),
        (gtm.MonitorRadiusAccounting, inspect_radius_accounting),
        (gtm.MonitorWap, inspect_wap),
        (gtm.MonitorWmi, inspect_wmi),
        (gtm.MonitorFirepass, inspect_firepass),
        (gtm.MonitorRealServer, inspect_real_server),
    )
    example = application if args.application_probes else original
    if args.monitor:
        by_name = {kind.KIND.rsplit("/", 1)[-1]: (kind, inspect)
                   for kind, inspect in (*original, *application, *additional)}
        try:
            example = tuple(by_name[name] for name in args.monitor)
        except KeyError as error:
            parser.error(f"unknown monitor kind {error.args[0]!r}")
    # Open an adaptor and add the source. The device itself gets no request.
    fixture = FixtureDevice.with_pool("/Common/unused", [("/Common/backend:80", 1)])
    with Adaptor.open({"dns": RestDriver(Connection.exchange(fixture))}) as adaptor:
        adaptor.add_source("dns", MonitorDefinitions(definitions))
        device = adaptor.device("dns")
        # Load all the selected monitors in one step, and then show each of them.
        keys = [device.key(kind, definitions[kind.KIND]["name"]) for kind, _ in example]
        view = device.load(keys=keys)
        for (_, inspect), key in zip(example, keys, strict=True):
            inspect(view, key.name)
        assert not fixture.log
    print("Device requests: 0")


if __name__ == "__main__":
    main()
