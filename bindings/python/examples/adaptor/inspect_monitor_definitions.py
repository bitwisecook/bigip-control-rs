# SPDX-License-Identifier: MIT

"""Inspect a pool's configured monitors in a local SCF."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm, sys

# A pool with two monitors and their parents.
CONFIGURATION = r"""
ltm monitor tcp /Common/checkout-tcp {
  defaults-from /Common/tcp
  interval 5
  timeout 16
}
ltm monitor http /Common/checkout-http {
  defaults-from /Common/http
  interval 10
  timeout 31
  send "GET /status HTTP/1.0\r\n\r\n"
  recv ready
}
ltm monitor http /Common/http {
  interval 5
  timeout 16
}
ltm pool /Common/checkout {
  monitor min 1 of { /Common/checkout-tcp /Common/checkout-http }
}
"""



HTTPS_MONITOR = "/Common/review-https"
UDP_MONITOR = "/Common/review-udp"
# An HTTPS monitor with its TLS profile, and a UDP monitor with its parent.
SECURE_AND_DATAGRAM = r"""
ltm monitor https /Common/review-https {
    defaults-from /Common/https
    interval 7
    timeout 22
    send "GET /ready HTTP/1.0\r\n\r\n"
    recv ready
    ssl-profile /Common/review-tls
}
ltm profile server-ssl /Common/review-tls {
    server-name backend.example.test
}
ltm monitor udp /Common/review-udp {
    defaults-from /Common/review-udp-parent
    interval 8
    timeout 25
    destination *:9001
    send "status"
    recv ready
}
ltm monitor udp /Common/review-udp-parent {
    interval 5
    timeout 16
}
"""


DNS_MONITOR = "/Common/verify-dns"
DNS = """
ltm monitor dns /Common/parentDns {
    qtype a
    interval 5
}
ltm monitor dns /Common/verify-dns {
    defaults-from /Common/parentDns
    qname ready.example.test
    qtype aaaa
    interval 15
    timeout 46
    accept-rcode no-error
    answer-contains query-type
}
"""

EXTERNAL_MONITOR = "/Common/checkExternal"
EXTERNAL = """
sys file ssl-cert /Common/monitor-ca.crt {
    revision 5
}
sys file external-monitor /Common/check-record {
    source-path file:/var/tmp/check-record.sh
    revision 3
    ca-file /Common/monitor-ca.crt
    certificate-verification true
}
ltm monitor external /Common/checkExternal {
    run /Common/check-record
    args "review-only"
    interval 12
    timeout 37
}
"""

def inspect_pool(device: Device) -> tuple[ltm.MonitorTcp, ltm.MonitorHttp]:
    # Load the pool with its monitors.
    view = device.load(ltm.Pool, "/Common/checkout", follow=["monitor"])
    pool = view.get(ltm.Pool, "/Common/checkout")
    assert pool is not None
    # The pool is available when a minimum of one monitor has success.
    rule = pool.monitor
    assert rule is not None and rule.mode == "at_least" and rule.minimum == 1
    assert rule.monitors.names == ("/Common/checkout-tcp", "/Common/checkout-http")
    tcp, http = rule.monitors
    assert isinstance(tcp, ltm.MonitorTcp) and isinstance(http, ltm.MonitorHttp)
    print(f"Configured quorum: {rule.minimum} of {len(rule.monitors)}")
    return tcp, http


def inspect_tcp(tcp: ltm.MonitorTcp) -> None:
    # The timeout is three times the interval and one second more, which is the usual value of
    # BIG-IP.
    assert tcp.interval == 5 and tcp.timeout == 16
    links: ltm.MonitorTcpLinks = tcp.links
    parent = links.defaults_from
    assert parent.name == "/Common/tcp" and parent.reason == "not-loaded"
    print(f"TCP timing: {tcp.interval} s interval, {tcp.timeout} s timeout")
    print(f"TCP parent: {parent.name} {parent.reason}")


def inspect_http(device: Device, http: ltm.MonitorHttp) -> None:
    assert http.send.startswith("GET /status HTTP/1.0") and http.recv == "ready"
    # Without the `follow` list, the view has the name of the parent only.
    shallow = device.load(ltm.MonitorHttp, http.name).get(ltm.MonitorHttp, http.name)
    assert shallow is not None
    links: ltm.MonitorHttpLinks = shallow.links
    assert links.defaults_from.reason == "not-loaded"
    # Follow the link. The monitor has its own interval, and its parent has another one.
    view = device.load(ltm.MonitorHttp, http.name, follow=["defaults_from"])
    child = view.get(ltm.MonitorHttp, http.name)
    assert child is not None
    parent = child.links.defaults_from
    assert parent.reason is None and parent.get().name == "/Common/http"
    assert child.interval == 10 and parent.get().interval == 5
    print(f"HTTP probe: GET /status; receive {http.recv}")
    print(f"HTTP parent: {parent.name} loaded; configured intervals {child.interval}/{parent.get().interval} s")



def inspect_https_probe(device: Device) -> ltm.MonitorHttps:
    # The HTTPS monitor sends this request and looks for the text "ready".
    view = device.load(ltm.MonitorHttps, HTTPS_MONITOR, follow=[])
    https = view.get(ltm.MonitorHttps, HTTPS_MONITOR)
    assert isinstance(https, ltm.MonitorHttps)
    assert https.send is not None and https.send.startswith("GET /ready HTTP/1.0")
    assert https.recv == "ready" and (https.interval, https.timeout) == (7, 22)
    print(f"HTTPS: GET /ready -> {https.recv}; interval {https.interval} s, timeout {https.timeout} s")
    return https


def inspect_https_tls(device: Device, https: ltm.MonitorHttps) -> None:
    links = https.links
    assert isinstance(links, ltm.MonitorHttpsLinks)
    # The server SSL profile of a monitor sets the server name of the TLS handshake.
    link = links.ssl_profile
    assert link.name == "/Common/review-tls" and link.reason == "not-loaded"
    followed = device.load(ltm.MonitorHttps, HTTPS_MONITOR, follow=["ssl-profile"])
    loaded = followed.get(ltm.MonitorHttps, HTTPS_MONITOR)
    assert loaded is not None
    tls = loaded.ssl_profile
    assert isinstance(tls, ltm.ProfileServerSsl)
    assert tls.name == link.name and tls.server_name == "backend.example.test"
    print(f"HTTPS TLS profile: {link.name} ({link.reason} before follow); configured SNI {tls.server_name}")


def inspect_udp_probe(device: Device) -> ltm.MonitorUdp:
    # The address `*` is the address of each pool member.
    view = device.load(ltm.MonitorUdp, UDP_MONITOR, follow=[])
    udp = view.get(ltm.MonitorUdp, UDP_MONITOR)
    assert isinstance(udp, ltm.MonitorUdp)
    assert str(udp.destination) == "*:9001" and (udp.send, udp.recv) == ("status", "ready")
    assert (udp.interval, udp.timeout) == (8, 25)
    print(f"UDP: {udp.destination} {udp.send} -> {udp.recv}; interval {udp.interval} s, timeout {udp.timeout} s")
    return udp


def inspect_udp_parent(device: Device, udp: ltm.MonitorUdp) -> None:
    links = udp.links
    assert isinstance(links, ltm.MonitorUdpLinks)
    # A monitor takes the values that it does not set from its parent.
    link = links.defaults_from
    assert link.name == "/Common/review-udp-parent" and link.reason == "not-loaded"
    followed = device.load(ltm.MonitorUdp, UDP_MONITOR, follow=["defaults-from"])
    loaded = followed.get(ltm.MonitorUdp, UDP_MONITOR)
    assert loaded is not None
    parent = loaded.defaults_from
    assert isinstance(parent, ltm.MonitorUdp)
    assert parent.name == link.name and parent.interval == 5
    print(f"UDP parent: {parent.name} ({link.reason} before follow); interval {parent.interval} s")


def inspect_dns_query(device: Device) -> ltm.MonitorDns:
    # This monitor asks for a name. It sets the result code and the type of the answer that it
    # accepts.
    view = device.load(ltm.MonitorDns, DNS_MONITOR)
    dns = view.get(ltm.MonitorDns, DNS_MONITOR)
    assert isinstance(dns, ltm.MonitorDns)
    assert dns.qname == "ready.example.test" and dns.qtype == ltm.MonitorDnsQtype.AAAA
    assert dns.accept_rcode == ltm.MonitorDnsAcceptRcode.NO_ERROR
    assert dns.answer_contains == ltm.MonitorDnsAnswerContains.QUERY_TYPE
    assert (dns.interval, dns.timeout) == (15, 46)
    print(f"DNS: {dns.qtype} {dns.qname}; {dns.accept_rcode}, {dns.answer_contains}; "
          f"interval {dns.interval} s, timeout {dns.timeout} s")
    return dns


def inspect_dns_parent(device: Device, dns: ltm.MonitorDns) -> None:
    links = dns.links
    assert isinstance(links, ltm.MonitorDnsLinks)
    # The parent asks for another type of record.
    parent = links.defaults_from
    assert parent.name == "/Common/parentDns" and parent.reason == "not-loaded"
    view = device.load(ltm.MonitorDns, DNS_MONITOR, follow=["defaults-from"])
    loaded = view.get(ltm.MonitorDns, DNS_MONITOR)
    assert isinstance(loaded, ltm.MonitorDns)
    parent_object = loaded.defaults_from
    assert isinstance(parent_object, ltm.MonitorDns)
    assert parent.name == parent_object.name and parent_object.qtype == ltm.MonitorDnsQtype.A
    print(f"DNS parent: {parent.name} ({parent.reason} before follow); query type {parent_object.qtype}")


def inspect_external_monitor(device: Device) -> ltm.MonitorExternal:
    # An external monitor runs a program from a file object.
    view = device.load(ltm.MonitorExternal, EXTERNAL_MONITOR)
    external = view.get(ltm.MonitorExternal, EXTERNAL_MONITOR)
    assert isinstance(external, ltm.MonitorExternal)
    assert external.args == "review-only" and (external.interval, external.timeout) == (12, 37)
    print(f"External monitor: args {external.args}, interval {external.interval} s, timeout {external.timeout} s")
    return external


def inspect_external_file(device: Device, external: ltm.MonitorExternal) -> sys.FileExternalMonitor:
    links = external.links
    assert isinstance(links, ltm.MonitorExternalLinks)
    # Follow the link to the file object. It gives the revision and the source, but not the
    # program text.
    run = links.run
    assert run.name == "/Common/check-record" and run.reason == "not-loaded"
    view = device.load(ltm.MonitorExternal, EXTERNAL_MONITOR, follow=["run"])
    loaded = view.get(ltm.MonitorExternal, EXTERNAL_MONITOR)
    assert isinstance(loaded, ltm.MonitorExternal)
    script = loaded.run
    assert isinstance(script, sys.FileExternalMonitor)
    assert script.name == run.name and script.revision == 3
    assert script.source_path == "file:/var/tmp/check-record.sh"
    print(f"External monitor file: {script.name}; revision {script.revision}; source {script.source_path}")
    return script


def inspect_external_ca(device: Device, script: sys.FileExternalMonitor) -> None:
    # The device verifies the source of the file with a CA certificate.
    shallow = device.load(sys.FileExternalMonitor, script.name, follow=[])
    saved = shallow.get(sys.FileExternalMonitor, script.name)
    assert isinstance(saved, sys.FileExternalMonitor) and saved.certificate_verification is True
    links = saved.links
    assert isinstance(links, sys.FileExternalMonitorLinks)
    ca = links.ca_file
    assert ca.name == "/Common/monitor-ca.crt" and ca.reason == "not-loaded"
    view = device.load(sys.FileExternalMonitor, script.name, follow=["ca-file"])
    followed = view.get(sys.FileExternalMonitor, script.name)
    assert isinstance(followed, sys.FileExternalMonitor)
    certificate = followed.ca_file
    assert isinstance(certificate, sys.FileSslCert) and certificate.name == ca.name
    assert certificate.revision == 5
    print(f"External monitor CA: {ca.name} ({ca.reason} before follow); revision {certificate.revision}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--secure-and-datagram", dest="scenario", action="store_const", const="secure-and-datagram",
        help="inspect saved HTTPS and UDP definitions",
    )
    mode.add_argument(
        "--dns", dest="scenario", action="store_const", const="dns",
        help="inspect a saved DNS query monitor",
    )
    mode.add_argument(
        "--external", dest="scenario", action="store_const", const="external",
        help="inspect a saved external monitor and its file references",
    )
    parser.set_defaults(scenario="pool")
    args = parser.parse_args()
    configurations = {
        "pool": CONFIGURATION, "secure-and-datagram": SECURE_AND_DATAGRAM,
        "dns": DNS, "external": EXTERNAL,
    }
    with TemporaryDirectory() as directory:
        path = Path(directory) / "monitors.scf"
        path.write_text(configurations[args.scenario], encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.scenario == "external":
                external = inspect_external_monitor(device)
                script = inspect_external_file(device, external)
                inspect_external_ca(device, script)
            elif args.scenario == "dns":
                dns = inspect_dns_query(device)
                inspect_dns_parent(device, dns)
            elif args.scenario == "secure-and-datagram":
                https = inspect_https_probe(device)
                inspect_https_tls(device, https)
                udp = inspect_udp_probe(device)
                inspect_udp_parent(device, udp)
            else:
                tcp, http = inspect_pool(device)
                inspect_tcp(tcp)
                inspect_http(device, http)
