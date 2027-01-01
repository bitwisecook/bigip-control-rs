# SPDX-License-Identifier: MIT

"""Compare declared mirroring addresses and a separate saved mirroring object."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.document import onboarding
from bigip_control.errors import InvalidError
from bigip_control.model import sys

# A declaration for Declarative Onboarding. It names two addresses of one device.
DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "mirror": {"class": "MirrorIp", "primaryIp": "192.0.2.10", "secondaryIp": "198.51.100.10"},
    },
}
CONFIGURATION = """
sys state-mirroring {
    addr 192.0.2.10
    peer-addr 192.0.2.11
    secondary-addr 198.51.100.10
    secondary-peer-addr 198.51.100.11
    state enabled
}
"""


def inspect_declared() -> None:
    # Read the declaration. This checks it against the schema and sends nothing.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    mirror = document.at("/Common/mirror")
    assert isinstance(mirror, onboarding.MirrorIp)
    assert (mirror.primary_ip, mirror.secondary_ip) == ("192.0.2.10", "198.51.100.10")
    try:
        # The addresses are different on each device. Without a device, the library cannot make
        # the native object.
        _ = mirror.object
    except InvalidError as error:
        assert error.code == "bigip.document.device"
        print(f"Declared mirroring: {mirror.primary_ip}, {mirror.secondary_ip}; projection {error.code}")
    else:
        raise AssertionError("Expected the fixture declaration to lack a bound device identity")


def inspect_saved(device: Device) -> None:
    # The saved configuration has one object for mirroring. It has the local addresses and those
    # of the peer.
    key = device.key(sys.StateMirroring, "")
    mirroring = device.load(keys=[key]).get(key)
    assert isinstance(mirroring, sys.StateMirroring) and mirroring.name == ""
    assert mirroring.state is True
    assert (str(mirroring.addr), str(mirroring.peer_addr)) == ("192.0.2.10", "192.0.2.11")
    assert (str(mirroring.secondary_addr), str(mirroring.secondary_peer_addr)) == ("198.51.100.10", "198.51.100.11")
    print(f"Saved mirroring: enabled {mirroring.state}; primary local {mirroring.addr}, peer {mirroring.peer_addr}")
    print(f"Secondary local {mirroring.secondary_addr}, peer {mirroring.secondary_peer_addr}")


if __name__ == "__main__":
    inspect_declared()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "mirroring.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            inspect_saved(adaptor.device("archive"))
