# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Run the shared operations, or read a snapshot and run a canary on simulated devices.

The program needs no BIG-IP system.

    python layers.py --typed
"""

import argparse
import ipaddress
import json
from pathlib import Path

from bigip_control import Adaptor, Connection, Estate, RestDriver, Stage, invoke, pool
from bigip_control.model import ltm
from bigip_control.transport.fixture import FixtureDevice

ROOT = Path(__file__).resolve().parents[3]


def typed_examples():
    # Read a virtual server and its default pool from a snapshot.
    device = Adaptor.open({"east": Connection.file(ROOT / "fixtures/checkout.scf")}).device("east")
    view = device.load(ltm.Virtual, "/Common/checkout", follow=["default_pool"])
    virtual = view.all(ltm.Virtual)["/Common/checkout"]

    # The address is an IP address of Python, and the link gives the pool.
    assert isinstance(virtual.destination.ip, ipaddress.IPv6Address)
    assert virtual.destination.route_domain == 7
    print(virtual.default_pool.name)

    # A canary on simulated devices: the change goes to one site, and then comes back.
    checkout, member = pool("/Common/checkout"), "/Common/web1:80"
    sites = {name: FixtureDevice.with_pool("/Common/checkout", [(member, 1)]) for name in ("east", "west")}
    estate = Estate(Adaptor.open({name: RestDriver(Connection.exchange(site)) for name, site in sites.items()}))
    canary = estate.transaction("release-7", Stage("canary", ["east"]))
    canary.edit_each(lambda authority, tx: tx.set(checkout, ["members", member, "ratio"], 5))
    # Commit the stage. Only the site "east" is in it, so the ratio of "west" stays 1.
    outcomes = canary.commit(timeout=30)
    assert [site.ratio("/Common/checkout", member) for site in sites.values()] == [5, 1]
    # Undo the change, and make sure that the old ratio is back.
    assert outcomes["east"].revert().committed
    assert sites["east"].ratio("/Common/checkout", member) == 1
    print("The canary was committed and reverted")


def main():
    parser = argparse.ArgumentParser(description="Run the operations of each layer")
    parser.add_argument("requests", nargs="*", type=Path)
    parser.add_argument("--typed", action="store_true")
    args = parser.parse_args()
    # A request file has the name of an operation and its input. The answer is JSON too.
    for filename in args.requests:
        request = json.loads(filename.read_text())
        response = invoke(request["operation"], request["input"])
        print(json.dumps(response))
    if args.typed:
        typed_examples()


if __name__ == "__main__":
    main()
