# SPDX-License-Identifier: MIT

"""Read five declared DNS monitor variants and their native projections."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.model import gtm

HTTP_REQUEST = r"HEAD /ready HTTP/1.0\r\n\r\n"
# All five monitors have these times.
COMMON = {"class": "GSLBMonitor", "interval": 20, "timeout": 60, "probeTimeout": 6}
DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "pingReview": {**COMMON, "monitorType": "gateway-icmp", "target": "192.0.2.61:*",
            "probeAttempts": 4, "probeInterval": 2},
        "httpReview": {**COMMON, "monitorType": "http", "target": "192.0.2.62:80",
            "send": HTTP_REQUEST, "receive": "200 OK"},
        "httpsReview": {**COMMON, "monitorType": "https", "target": "192.0.2.63:443", "ciphers": "DEFAULT",
            "send": HTTP_REQUEST, "receive": "200 OK", "clientCertificate": "/Common/review-client.crt"},
        "tcpReview": {**COMMON, "monitorType": "tcp", "target": "192.0.2.64:2345",
            "send": "ping", "receive": "pong"},
        "udpReview": {**COMMON, "monitorType": "udp", "target": "192.0.2.65:3456", "send": "status",
            "receive": "ready", "probeAttempts": 2, "probeInterval": 3, "debugEnabled": False},
    },
}


def inspect_common(monitor: onboarding.GslbMonitor) -> None:
    assert (monitor.interval, monitor.timeout, monitor.probe_timeout) == (20, 60, 6)
    print(f"Monitor {monitor.monitor_type}: {monitor.target}, interval {monitor.interval} s, timeout {monitor.timeout} s, probe timeout {monitor.probe_timeout} s")


def inspect_gateway_icmp(document: Document) -> None:
    icmp = document.at("/Common/pingReview")
    assert isinstance(icmp, onboarding.GslbMonitorGatewayIcmp)
    inspect_common(icmp)
    assert icmp.monitor_type == onboarding.GslbMonitorMonitorType.GATEWAY_ICMP
    # A gateway ICMP monitor has no port, so the native object has an asterisk in its place.
    native_icmp = icmp.object
    assert isinstance(native_icmp, gtm.MonitorGatewayIcmp)
    assert str(native_icmp.destination) == icmp.target == "192.0.2.61:*"
    assert (native_icmp.probe_attempts, native_icmp.probe_interval) == (icmp.probe_attempts, icmp.probe_interval) == (4, 2)
    print(f"Gateway ICMP: {icmp.probe_attempts} configured attempts, probe interval {icmp.probe_interval}")


def inspect_http(document: Document) -> None:
    http = document.at("/Common/httpReview")
    assert isinstance(http, onboarding.GslbMonitorHttp)
    inspect_common(http)
    # The monitor sends this request and looks for the text in the response.
    native_http = http.object
    assert isinstance(native_http, gtm.MonitorHttp)
    assert str(native_http.destination) == http.target == "192.0.2.62:80"
    assert native_http.send == http.send == HTTP_REQUEST and native_http.recv == http.receive == "200 OK"
    print(f"HTTP response text: {http.receive}")


def inspect_https(document: Document) -> None:
    https = document.at("/Common/httpsReview")
    assert isinstance(https, onboarding.GslbMonitorHttps)
    inspect_common(https)
    native_https = https.object
    assert isinstance(native_https, gtm.MonitorHttps)
    assert str(native_https.destination) == https.target == "192.0.2.63:443"
    assert native_https.send == https.send == HTTP_REQUEST and native_https.recv == https.receive == "200 OK"
    assert native_https.cipherlist == https.ciphers == "DEFAULT"
    # The certificate must already be on the device, so the declaration has only a reference.
    cert = https.client_certificate
    assert isinstance(cert, DeviceLink)
    native_cert = native_https.links.cert
    assert native_cert.name == cert.path == "/Common/review-client.crt" and native_cert.reason == "not-loaded"
    print(f"HTTPS: ciphers {https.ciphers}, certificate {cert.path} {native_cert.reason}")


def inspect_tcp(document: Document) -> None:
    tcp = document.at("/Common/tcpReview")
    assert isinstance(tcp, onboarding.GslbMonitorTcp)
    inspect_common(tcp)
    # A TCP monitor sends a text and looks for another one.
    native_tcp = tcp.object
    assert isinstance(native_tcp, gtm.MonitorTcp)
    assert str(native_tcp.destination) == tcp.target == "192.0.2.64:2345"
    assert native_tcp.send == tcp.send == "ping" and native_tcp.recv == tcp.receive == "pong"
    print(f"TCP text: {tcp.send} -> {tcp.receive}")


def inspect_udp(document: Document) -> None:
    udp = document.at("/Common/udpReview")
    assert isinstance(udp, onboarding.GslbMonitorUdp)
    inspect_common(udp)
    # UDP has no connection, so the number of the attempts is important.
    native_udp = udp.object
    assert isinstance(native_udp, gtm.MonitorUdp)
    assert str(native_udp.destination) == udp.target == "192.0.2.65:3456"
    assert native_udp.send == udp.send == "status" and native_udp.recv == udp.receive == "ready"
    assert (native_udp.probe_attempts, native_udp.probe_interval) == (udp.probe_attempts, udp.probe_interval) == (2, 3)
    assert native_udp.debug == udp.debug_enabled is False
    print(f"UDP text: {udp.send} -> {udp.receive}, attempts {udp.probe_attempts}, probe interval {udp.probe_interval}, debug {udp.debug_enabled}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_gateway_icmp(document)
    inspect_http(document)
    inspect_https(document)
    inspect_tcp(document)
    inspect_udp(document)
