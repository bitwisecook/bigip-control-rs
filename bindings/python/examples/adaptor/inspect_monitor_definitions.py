# SPDX-License-Identifier: MIT

"""Inspect a pool's configured monitors in a local SCF."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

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


def inspect_pool(device: Device) -> tuple[ltm.MonitorTcp, ltm.MonitorHttp]:
    view = device.load(ltm.Pool, "/Common/checkout", follow=["monitor"])
    pool = view.get(ltm.Pool, "/Common/checkout")
    assert pool is not None
    rule = pool.monitor
    assert rule is not None and rule.mode == "at_least" and rule.minimum == 1
    assert rule.monitors.names == ("/Common/checkout-tcp", "/Common/checkout-http")
    tcp, http = rule.monitors
    assert isinstance(tcp, ltm.MonitorTcp) and isinstance(http, ltm.MonitorHttp)
    print(f"Configured quorum: {rule.minimum} of {len(rule.monitors)}")
    return tcp, http


def inspect_tcp(tcp: ltm.MonitorTcp) -> None:
    assert tcp.interval == 5 and tcp.timeout == 16
    links: ltm.MonitorTcpLinks = tcp.links
    parent = links.defaults_from
    assert parent.name == "/Common/tcp" and parent.reason == "not-loaded"
    print(f"TCP timing: {tcp.interval} s interval, {tcp.timeout} s timeout")
    print(f"TCP parent: {parent.name} {parent.reason}")


def inspect_http(device: Device, http: ltm.MonitorHttp) -> None:
    assert http.send.startswith("GET /status HTTP/1.0") and http.recv == "ready"
    shallow = device.load(ltm.MonitorHttp, http.name).get(ltm.MonitorHttp, http.name)
    assert shallow is not None
    links: ltm.MonitorHttpLinks = shallow.links
    assert links.defaults_from.reason == "not-loaded"
    view = device.load(ltm.MonitorHttp, http.name, follow=["defaults_from"])
    child = view.get(ltm.MonitorHttp, http.name)
    assert child is not None
    parent = child.links.defaults_from
    assert parent.reason is None and parent.get().name == "/Common/http"
    assert child.interval == 10 and parent.get().interval == 5
    print(f"HTTP probe: GET /status; receive {http.recv}")
    print(f"HTTP parent: {parent.name} loaded; configured intervals {child.interval}/{parent.get().interval} s")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "monitors.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            tcp, http = inspect_pool(device)
            inspect_tcp(tcp)
            inspect_http(device, http)
