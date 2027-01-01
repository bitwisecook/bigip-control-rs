# SPDX-License-Identifier: MIT

"""Inspect saved generic IP and SCTP profile settings and their parent links."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile ipother /Common/reviewIpBase {
    idle-timeout 60
}
ltm profile ipother /Common/reviewIp {
    defaults-from /Common/reviewIpBase
    idle-timeout 120
    ip-ttl-mode set
    ip-ttl-v4 42
    ip-ttl-v6 50
}
ltm profile sctp /Common/reviewSctpBase {
    heartbeat-interval 30
}
ltm profile sctp /Common/reviewSctp {
    defaults-from /Common/reviewSctpBase
    idle-timeout 240
    heartbeat-interval 45
    heartbeat-max-burst 2
    client-side-multihoming enabled
}
"""


def inspect_ip_settings(ip: ltm.ProfileIpother) -> None:
    assert isinstance(ip, ltm.ProfileIpother)
    # This profile is for a protocol other than TCP, UDP and SCTP. The mode "set" writes its own
    # TTL into each packet.
    assert ip.idle_timeout == 120
    assert ip.ip_ttl_mode == ltm.ProfileIpotherIpTtlMode.SET
    assert (ip.ip_ttl_v4, ip.ip_ttl_v6) == (42, 50)
    print(
        f"Generic IP: idle timeout {ip.idle_timeout}, TTL mode {ip.ip_ttl_mode}, "
        f"IPv4 {ip.ip_ttl_v4}, IPv6 {ip.ip_ttl_v6}"
    )


def inspect_sctp_settings(sctp: ltm.ProfileSctp) -> None:
    assert isinstance(sctp, ltm.ProfileSctp)
    # An SCTP client can have more than one address. The profile permits this on the client side.
    assert (sctp.idle_timeout, sctp.heartbeat_interval, sctp.heartbeat_max_burst) == (240, 45, 2)
    assert sctp.client_side_multihoming is True
    print(
        f"SCTP: idle timeout {sctp.idle_timeout}, heartbeat interval {sctp.heartbeat_interval}, "
        f"heartbeat max burst {sctp.heartbeat_max_burst}, client multihoming {sctp.client_side_multihoming}"
    )


def inspect_ip_parent(device: Device) -> None:
    key = device.key(ltm.ProfileIpother, "/Common/reviewIp")
    # Load the profile without its parent. Then load it again and follow the link.
    ip = device.load(keys=[key]).get(key)
    ip_links = ip.links
    ip_link = ip_links.defaults_from
    assert ip_link.name == "/Common/reviewIpBase" and ip_link.reason == "not-loaded"
    ip_parent = device.load(keys=[key], follow=["defaults-from"]).get(key).links.defaults_from.get()
    assert isinstance(ip_parent, ltm.ProfileIpother) and ip_parent.idle_timeout == 60
    print(f"Generic IP parent {ip_link.name}: {ip_link.reason} before follow, idle timeout {ip_parent.idle_timeout}")


def inspect_sctp_parent(device: Device) -> None:
    key = device.key(ltm.ProfileSctp, "/Common/reviewSctp")
    # Do the same for the SCTP profile. Its parent has the same class.
    sctp = device.load(keys=[key]).get(key)
    sctp_links = sctp.links
    sctp_link = sctp_links.defaults_from
    assert sctp_link.name == "/Common/reviewSctpBase" and sctp_link.reason == "not-loaded"
    sctp_parent = device.load(keys=[key], follow=["defaults-from"]).get(key).links.defaults_from.get()
    assert isinstance(sctp_parent, ltm.ProfileSctp) and sctp_parent.heartbeat_interval == 30
    print(f"SCTP parent {sctp_link.name}: {sctp_link.reason} before follow, heartbeat interval {sctp_parent.heartbeat_interval}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "transport-profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            ip_key = device.key(ltm.ProfileIpother, "/Common/reviewIp")
            sctp_key = device.key(ltm.ProfileSctp, "/Common/reviewSctp")
            # One load can read objects of different kinds.
            view = device.load(keys=[ip_key, sctp_key])
            inspect_ip_settings(view.get(ip_key))
            inspect_sctp_settings(view.get(sctp_key))
            inspect_ip_parent(device)
            inspect_sctp_parent(device)
