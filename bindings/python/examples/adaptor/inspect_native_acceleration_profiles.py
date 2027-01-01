# SPDX-License-Identifier: MIT

"""Inspect saved FastHTTP and traffic acceleration settings and their parents."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile fasthttp /Common/reviewFastHttpBase {
    connpool-max-size 128
}
ltm profile fasthttp /Common/reviewFastHttp {
    defaults-from /Common/reviewFastHttpBase
    connpool-min-size 8
    connpool-max-size 256
    connpool-max-reuse 32
}
ltm profile traffic-acceleration /Common/reviewAccelerationBase {
    tcp-handshake-timeout 5000
}
ltm profile traffic-acceleration /Common/reviewAcceleration {
    defaults-from /Common/reviewAccelerationBase
    tcp-handshake-timeout 4000
    idle-timeout 120000
    time-wait-timeout 1500
}
"""


def inspect_fast_http(device: Device) -> None:
    # A FastHTTP profile keeps connections to the servers in a pool, and uses them again.
    key = device.key(ltm.ProfileFasthttp, "/Common/reviewFastHttp")
    view = device.load(keys=[key])
    profile = view.get(key)
    assert isinstance(profile, ltm.ProfileFasthttp)
    assert (profile.connpool_min_size, profile.connpool_max_size, profile.connpool_max_reuse) == (8, 256, 32)
    print(
        f"FastHTTP pool: minimum {profile.connpool_min_size}, "
        f"maximum {profile.connpool_max_size}, reuse limit {profile.connpool_max_reuse}"
    )


def inspect_acceleration(device: Device) -> None:
    # These three times are in milliseconds.
    key = device.key(ltm.ProfileTrafficAcceleration, "/Common/reviewAcceleration")
    view = device.load(keys=[key])
    profile = view.get(key)
    assert isinstance(profile, ltm.ProfileTrafficAcceleration)
    assert (profile.tcp_handshake_timeout, profile.idle_timeout, profile.time_wait_timeout) == (4000, 120000, 1500)
    print(
        f"Traffic acceleration timers: handshake {profile.tcp_handshake_timeout}, "
        f"idle {profile.idle_timeout}, TIME-WAIT {profile.time_wait_timeout}"
    )


def inspect_fast_http_parent(device: Device) -> None:
    key = device.key(ltm.ProfileFasthttp, "/Common/reviewFastHttp")
    view = device.load(keys=[key])
    fast = view.get(key)
    fast_links = fast.links
    # The profile names its parent. Load it again with the link to read the value of the parent.
    link = fast_links.defaults_from
    assert link.name == "/Common/reviewFastHttpBase" and link.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["defaults-from"])
    loaded = followed_view.get(key)
    fast_parent_link = loaded.links.defaults_from
    parent = fast_parent_link.get()
    assert isinstance(parent, ltm.ProfileFasthttp) and parent.connpool_max_size == 128
    print(f"FastHTTP parent {link.name}: {link.reason} before follow, pool maximum {parent.connpool_max_size}")


def inspect_acceleration_parent(device: Device) -> None:
    key = device.key(ltm.ProfileTrafficAcceleration, "/Common/reviewAcceleration")
    view = device.load(keys=[key])
    acceleration = view.get(key)
    acceleration_links = acceleration.links
    # The other profile type has the same link, but its parent has its own class.
    link = acceleration_links.defaults_from
    assert link.name == "/Common/reviewAccelerationBase" and link.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["defaults-from"])
    loaded = followed_view.get(key)
    acceleration_parent_link = loaded.links.defaults_from
    parent = acceleration_parent_link.get()
    assert isinstance(parent, ltm.ProfileTrafficAcceleration) and parent.tcp_handshake_timeout == 5000
    print(f"Traffic acceleration parent {link.name}: {link.reason} before follow, handshake {parent.tcp_handshake_timeout}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "acceleration-profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_fast_http(device)
            inspect_acceleration(device)
            inspect_fast_http_parent(device)
            inspect_acceleration_parent(device)
