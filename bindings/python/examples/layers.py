# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Run the shared operations, or read a snapshot and run a canary on simulated devices."""

import argparse
import ipaddress
import json
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, Connection, Estate, RestDriver, Stage, invoke, pool
from bigip_control.model.objects import View
from bigip_control.transport.fixture import FixtureDevice

ROOT = Path(__file__).resolve().parents[3]


def typed_examples():
    driver = ArchiveDriver(Connection.file(ROOT / "fixtures/checkout.scf"))
    device = Adaptor.open({"east": driver}).device("east")
    loaded = device.load("ltm/virtual", "/Common/checkout", follow=["default-pool"])
    virtual = View.from_observations(loaded).ltm.virtuals["/Common/checkout"]
    assert isinstance(virtual.destination.ip, ipaddress.IPv6Address)
    assert virtual.destination.route_domain == 7
    print(virtual.links.default_pool.path)

    # A canary on simulated devices: the change goes to one site, and then comes back.
    checkout, member = pool("/Common/checkout"), "/Common/web1:80"
    sites = {name: FixtureDevice.with_pool("/Common/checkout", [(member, 1)]) for name in ("east", "west")}
    estate = Estate(Adaptor.open({name: RestDriver(Connection.exchange(site)) for name, site in sites.items()}))
    canary = estate.transaction("release-7", Stage("canary", ["east"]))
    canary.edit_each(lambda authority, tx: tx.set(checkout, ["members", member, "ratio"], 5))
    outcomes = canary.commit(timeout=30)
    assert [site.ratio("/Common/checkout", member) for site in sites.values()] == [5, 1]
    assert outcomes["east"].revert().committed
    assert sites["east"].ratio("/Common/checkout", member) == 1
    print("The canary was committed and reverted")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("requests", nargs="*", type=Path)
    parser.add_argument("--typed", action="store_true")
    args = parser.parse_args()
    for filename in args.requests:
        request = json.loads(filename.read_text())
        response = invoke(request["operation"], request["input"])
        print(json.dumps(response))
    if args.typed:
        typed_examples()


if __name__ == "__main__":
    main()
