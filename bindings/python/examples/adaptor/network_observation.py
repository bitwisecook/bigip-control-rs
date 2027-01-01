# SPDX-License-Identifier: MIT

"""Inspect three network object types from a local observation source."""

from bigip_control import Adaptor, Connection, FieldState, Observation, RestDriver
from bigip_control.model.net import Self, Trunk, Vlan
from bigip_control.transport.fixture import FixtureDevice

# One known field for each object.
RECORDS = {
    ("net/vlan", "/P/frontend"): ("tag", 230),
    ("net/self", "/P/frontend-ip"): ("address", "192.0.2.7/24"),
    ("net/trunk", "/P/uplink"): ("bandwidth", 10000),
}


# A source gives observations to the adaptor. The records are not complete, so the other fields
# are unread.
class Observations:
    name = "network-fixture"

    def observe(self, keys):
        facts = []
        for key in keys:
            field, value = RECORDS[(key.kind, key.name)]
            observation = Observation(key, source=self.name, complete=False)
            observation.set(field, FieldState.explicit(value))
            facts.append(observation)
        return facts


def inspect_network(view):
    # Each object has its own class, and each field has its type.
    vlan = view.get(Vlan, "/P/frontend")
    self_ip = view.get(Self, "/P/frontend-ip")
    trunk = view.get(Trunk, "/P/uplink")
    assert vlan is not None and vlan.tag == 230
    assert self_ip is not None and str(self_ip.address) == "192.0.2.7/24"
    assert trunk is not None and trunk.bandwidth == 10000
    print(f"VLAN {vlan.tag}, self IP {self_ip.address}, trunk bandwidth {trunk.bandwidth}")


def main():
    # Open an adaptor and add the source. The device itself gets no request.
    fixture = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
    with Adaptor.open({"site": RestDriver(Connection.exchange(fixture))}) as adaptor:
        adaptor.add_source("site", Observations())
        device = adaptor.device("site")
        keys = [
            device.key(Vlan, "/P/frontend"),
            device.key(Self, "/P/frontend-ip"),
            device.key(Trunk, "/P/uplink"),
        ]
        # Load the three objects in one step.
        inspect_network(device.load(keys=keys))
        assert not fixture.log


if __name__ == "__main__":
    main()
