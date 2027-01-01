# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Change an Access profile through a copy, and then change the copy."""

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.transport.fixture import FixtureDevice

PROFILE = "/P/portal"


def change_by_copy(device, profile, item):
    """Make the change in a copy. The virtual server then uses the copy."""
    with device.transaction() as tx:
        tx.activation(profile, "copy")
        tx.set(item, ["caption"], "First")
        assert tx.commit().committed


def follow_copy(device, profile, item):
    """Find the copy that traffic uses, and change it under the name of the original."""
    copy = device.present_copy(profile)
    # The key names the copy. The version changes with each change of the copy.
    assert copy is not None and copy.key.name != PROFILE and copy.version
    with device.transaction() as tx:
        # Without this line, the preview has a blocker, because traffic does not use the original.
        tx.follow_copies()
        tx.set(item, ["caption"], "Second")
        tx.load()
        return tx.preview()


def main():
    # The fixture is a device in memory, with a virtual server that uses the Access profile.
    lab = FixtureDevice.with_pool("/P/checkout", [("/P/web1:8443", 2)])
    lab.add_portal(PROFILE)
    lab.serve("/P/vs", PROFILE)
    with Adaptor.open({"east": RestDriver(Connection.exchange(lab))}) as adaptor:
        device = adaptor.device("east")
        profile = device.key("apm/profile/access", PROFILE)
        item = device.key("apm/policy/policy-item", "/P/portal_ent")
        # Before the first change, traffic uses the original.
        assert device.present_copy(profile) is None
        change_by_copy(device, profile, item)
        preview = follow_copy(device, profile, item)
        print(f"The change of the copy is ready: {preview.is_ready()}")


if __name__ == "__main__":
    main()
