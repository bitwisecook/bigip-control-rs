# SPDX-License-Identifier: MIT

"""Inspect simulated UDP profiles and preview a change without sending it."""

import json

from bigip_control import Adaptor, BigipError, Connection, Device, RestDriver
from bigip_control.model import ltm
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

CHILD = "/Common/review-udp"
PARENT = "/Common/base-udp"
ROOT = "/mgmt/tm/ltm/profile/udp/"


# This carrier gives two saved profiles, and it accepts no write.
class ProfileFixture(Exchange):
    """Supply two known profiles and refuse outbound mutations."""

    def __init__(self) -> None:
        self.base = FixtureDevice.with_pool("/Common/review", [])
        self.methods: list[str] = []
        self.profiles = {
            f"{ROOT}~Common~review-udp": {
                "name": "review-udp",
                "fullPath": CHILD,
                "generation": 12,
                "idleTimeout": 45,
                "datagramLoadBalancing": "enabled",
                "defaultsFrom": PARENT,
            },
            f"{ROOT}~Common~base-udp": {
                "name": "base-udp",
                "fullPath": PARENT,
                "generation": 12,
                "idleTimeout": 60,
                "datagramLoadBalancing": "disabled",
            },
        }

    def send(self, request: Request) -> Response:
        self.methods.append(request.method)
        if request.method != "GET":
            raise AssertionError("This exchange accepts only reads")
        record = self.profiles.get(request.target.partition("?")[0])
        if record is None:
            return self.base.send(request)
        return Response(200, (), json.dumps(record).encode())


def read_child(device: Device) -> ltm.ProfileUdp:
    # Load the profile without its parent.
    view = device.load(ltm.ProfileUdp, CHILD, follow=[])
    child = view.get(ltm.ProfileUdp, CHILD)
    assert isinstance(child, ltm.ProfileUdp)
    assert child.idle_timeout == 45 and child.datagram_load_balancing is True
    print(f"Child: idle timeout {child.idle_timeout}; datagram balancing {child.datagram_load_balancing}")
    return child


def read_parent(device: Device, child: ltm.ProfileUdp) -> None:
    links = child.links
    assert isinstance(links, ltm.ProfileUdpLinks)
    link = links.defaults_from
    assert link.name == PARENT and link.reason == "not-loaded"
    # Load the parent by the name from the link. This is a read of its own, at a later time.
    view = device.load(ltm.ProfileUdp, link.name, follow=[])
    parent = view.get(ltm.ProfileUdp, link.name)
    assert isinstance(parent, ltm.ProfileUdp)
    assert parent.idle_timeout == 60 and parent.datagram_load_balancing is False
    print(f"Parent: {link.name} ({link.reason} in child view); separate timeout {parent.idle_timeout}")


def preview_timeout(device: Device, child: ltm.ProfileUdp) -> None:
    tx = device.transaction()
    draft = tx.edit(child)
    assert isinstance(draft, ltm.ProfileUdpEdit)
    # Put a new timeout in the draft. Then load the present state for the preview.
    draft.idle_timeout = 90
    tx.load(timeout=10)
    preview = tx.preview()
    # The preview shows the old value and the new value. It also has a blocker, because no lab
    # record permits this write.
    (change,) = preview.changes
    assert change["path"] == ["idle-timeout"]
    assert change["before"] == 45 and change["edit"]["value"] == 90
    assert len(preview.units) == 1
    assert preview.blocker_codes == ["bigip.qualify.capability"]
    try:
        # The check refuses the change, and the device gets no write.
        tx.qualify()
    except BigipError as error:
        assert error.code == "bigip.qualify.capability"
        print(f"Proposed timeout: {change['before']} -> {draft.idle_timeout}; qualification {error.code}")
    else:
        raise AssertionError("Expected this fixture to lack the write capability")
    # The object from the first load keeps its value.
    assert child.idle_timeout == 45


if __name__ == "__main__":
    # Open an adaptor on the carrier. Then do two reads and one preview.
    fixture = ProfileFixture()
    with Adaptor.open({"review": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("review")
        child = read_child(device)
        read_parent(device, child)
        preview_timeout(device, child)
    assert fixture.methods and set(fixture.methods) == {"GET"}
    print("Fixture received only reads")
