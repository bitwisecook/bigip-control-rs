# SPDX-License-Identifier: MIT

"""Inspect a saved TCP profile and load its named parent separately."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CHILD = "/Common/checkout-client"
PARENT = "/Common/checkout-base"
CONFIGURATION = """
ltm profile tcp /Common/checkout-base {
    idle-timeout 240
    nagle disabled
    delayed-acks enabled
}
ltm profile tcp /Common/checkout-client {
    defaults-from /Common/checkout-base
    idle-timeout 120
    nagle auto
}
"""


def inspect_child(device: Device) -> None:
    # Load only the profile. Its parent is not in the view.
    view = device.load(ltm.ProfileTcp, CHILD, follow=[])
    child = view.get(ltm.ProfileTcp, CHILD)
    assert isinstance(child, ltm.ProfileTcp)
    assert child.idle_timeout == 120 and child.nagle == ltm.ProfileTcpNagle.AUTO
    # The profile does not set this field. The state is "unset", and the library does not put the
    # value of the parent here.
    state = child.field_state("delayed-acks")
    assert state.state == "unset"
    print(f"Child: idle timeout {child.idle_timeout}; Nagle {child.nagle}; delayed ACKs {state.state}")
    links = child.links
    assert isinstance(links, ltm.ProfileTcpLinks)
    link = links.defaults_from
    assert link.name == PARENT and link.reason == "not-loaded"
    print(f"Parent link: {link.name} ({link.reason})")


def inspect_parent(device: Device) -> None:
    # Follow the link to the parent. The parent sets the field.
    view = device.load(ltm.ProfileTcp, CHILD, follow=["defaults-from"])
    child = view.get(ltm.ProfileTcp, CHILD)
    assert child is not None
    parent = child.defaults_from
    assert isinstance(parent, ltm.ProfileTcp)
    assert parent.name == PARENT and child.links.defaults_from.reason is None
    assert parent.idle_timeout == 240 and parent.delayed_acks is True
    assert child.field_state("delayed-acks").state == "unset"
    print(f"Loaded parent: {parent.name}; idle timeout {parent.idle_timeout}; delayed ACKs enabled")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "tcp-profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_child(device)
            inspect_parent(device)
