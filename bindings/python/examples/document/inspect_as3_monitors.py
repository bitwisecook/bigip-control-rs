# SPDX-License-Identifier: MIT

"""Inspect declared HTTPS, TCP and UDP health monitor inputs."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/web"
HTTPS_REQUEST = r"GET /ready HTTP/1.0\r\n\r\n"
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "backends": {
                "class": "Pool",
                "monitors": [
                    {"use": "httpsHealth"},
                    {"use": "streamHealth"},
                    {"use": "datagramHealth"},
                ],
                "members": [{"servicePort": 8443, "serverAddresses": ["192.0.2.81"]}],
            },
            "httpsHealth": {
                "class": "Monitor", "monitorType": "https",
                "send": HTTPS_REQUEST, "receive": "ready", "targetPort": 8443,
                "clientTLS": {"bigip": "/Common/serverssl"},
            },
            "streamHealth": {
                "class": "Monitor", "monitorType": "tcp",
                "interval": 7, "timeout": 22, "send": "ping", "receive": "pong", "targetPort": 9000,
            },
            "datagramHealth": {
                "class": "Monitor", "monitorType": "udp",
                "interval": 8, "timeout": 25, "send": "status", "receive": "ready", "targetPort": 9001,
            },
        },
    },
}


def read_monitors(document: Document) -> tuple[as3.MonitorHttps, as3.MonitorTcp, as3.MonitorUdp]:
    pool = document.at(f"{APPLICATION}/backends")
    assert isinstance(pool, as3.Pool) and pool.monitors is not None
    # The pool refers to three monitors. Each of them has its own class.
    https, tcp, udp = pool.monitors
    assert isinstance(https, as3.MonitorHttps)
    assert isinstance(tcp, as3.MonitorTcp)
    assert isinstance(udp, as3.MonitorUdp)
    print(f"Declared pool monitors: {https.monitor_type}, {tcp.monitor_type}, {udp.monitor_type}")
    return https, tcp, udp


def read_https(https: as3.MonitorHttps) -> None:
    assert https.send == HTTPS_REQUEST and https.receive == "ready"
    assert https.target_port == 8443
    # The monitor uses a TLS profile that is already on the device.
    link = https.client_tls
    assert isinstance(link, DeviceLink)
    assert link.path == "/Common/serverssl" and link.kinds == ("ltm/profile/server-ssl",)
    print(f"HTTPS port {https.target_port}: receive {https.receive}; TLS profile {link.path}")


def read_tcp(tcp: as3.MonitorTcp) -> None:
    # The monitor sends "ping" and looks for "pong" in the reply.
    assert (tcp.target_port, tcp.interval, tcp.timeout) == (9000, 7, 22)
    assert (tcp.send, tcp.receive) == ("ping", "pong")
    print(f"TCP port {tcp.target_port}: {tcp.send} -> {tcp.receive}; interval {tcp.interval} s, timeout {tcp.timeout} s")


def read_udp(udp: as3.MonitorUdp) -> None:
    # UDP has no connection, so the reply is the only proof that the service works.
    assert (udp.target_port, udp.interval, udp.timeout) == (9001, 8, 25)
    assert (udp.send, udp.receive) == ("status", "ready")
    print(f"UDP port {udp.target_port}: {udp.send} -> {udp.receive}; interval {udp.interval} s, timeout {udp.timeout} s")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    https, tcp, udp = read_monitors(document)
    read_https(https)
    read_tcp(tcp)
    read_udp(udp)
