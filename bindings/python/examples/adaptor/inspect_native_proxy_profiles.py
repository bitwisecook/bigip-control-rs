# SPDX-License-Identifier: MIT

"""Read saved HTTP CONNECT and SOCKS profile settings without opening a connection."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile http-proxy-connect /Common/reviewConnect {
    default-state disabled
}
ltm profile socks /Common/reviewSocks {
    default-connect-handling deny
    protocol-versions { socks5 }
}
"""


def inspect_http_connect(device: Device) -> None:
    # An HTTP CONNECT profile lets a client open a tunnel through the virtual server.
    key = device.key(ltm.ProfileHttpProxyConnect, "/Common/reviewConnect")
    view = device.load(keys=[key])
    connect = view.get(key)
    assert isinstance(connect, ltm.ProfileHttpProxyConnect)
    assert connect.default_state is False
    print(f"HTTP CONNECT profile: default state {connect.default_state}")


def inspect_socks(device: Device) -> None:
    # A SOCKS profile does the same for SOCKS clients. Here it denies a connection that no rule
    # permits.
    key = device.key(ltm.ProfileSocks, "/Common/reviewSocks")
    view = device.load(keys=[key])
    socks = view.get(key)
    assert isinstance(socks, ltm.ProfileSocks)
    assert socks.default_connect_handling == ltm.ProfileSocksDefaultConnectHandling.DENY
    assert socks.protocol_versions == (ltm.ProfileSocksProtocolVersions.SOCKS5,)
    versions = ", ".join(str(version) for version in socks.protocol_versions)
    print(f"SOCKS profile: default connect handling {socks.default_connect_handling}, versions {versions}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "proxy-profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_http_connect(device)
            inspect_socks(device)
