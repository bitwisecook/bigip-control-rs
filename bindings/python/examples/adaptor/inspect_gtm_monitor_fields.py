# SPDX-License-Identifier: MIT

"""Inspect five BIG-IP DNS monitor definitions in one offline fixture."""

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


def main() -> None:
    path = Path(__file__).with_name("gtm-monitor-fields.json")
    definitions = json.loads(path.read_text(encoding="utf-8"))
    example = (
        (gtm.MonitorHttp, inspect_http),
        (gtm.MonitorHttps, inspect_https),
        (gtm.MonitorTcp, inspect_tcp),
        (gtm.MonitorTcpHalfOpen, inspect_half_open),
        (gtm.MonitorUdp, inspect_udp),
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
