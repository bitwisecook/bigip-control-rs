#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Add an address pool kind, a placement rule, an allocator and names to an estate.

The program uses a simulated device, so it needs no BIG-IP system.
"""

import argparse
import threading
import time
from ipaddress import IPv4Address
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from bigip_control import (
    Adaptor,
    Connection,
    Estate,
    EstateDefinition,
    Providers,
    RestDriver,
    Stage,
    names_for_placement,
)
from bigip_control.extension import (
    Allocation,
    Binding,
    Candidates,
    ExtensionError,
    NameRequest,
    Proof,
    ProposedName,
    Proposal,
    Query,
    adopted,
)
from bigip_control.transport.fixture import FixtureDevice

VIP_POOL = "acme/vip-pool"

# The estate has two devices, a role that selects units, and an address pool of your own kind.
ESTATE = """\
estate edge
device edge-1 -labels {site east}
device edge-2 -labels {site west}
role edge -folder /P -choose has_pool
rule one-pool -placement one_pool
custom acme/vip-pool web -version 1 -labels {purpose public-web scope internet} -on edge-2
"""

# The application has a virtual server and a pool. Its address comes later, from the allocator.
WORKLOAD = """
version: 1
application: checkout
owner: payments
components:
  web:
    kind: ltm/virtual
    role: edge
    spec:
      destination: {deferred: web.destination}
  backend:
    kind: ltm/pool
    role: edge
    spec:
      load-balancing-mode: ratio-member
"""

AUTHORITIES = {"edge": {"edge-2": "edge-2"}}


def vip_pools(unit: dict[str, Any]) -> list[dict[str, Any]]:
    return [item for item in unit.get("customs", []) if item["kind"] == VIP_POOL]


def has_pool(part: dict[str, Any]) -> list[str]:
    """Select the units that have an address pool."""
    return [unit["name"] for unit in part["units"] if vip_pools(unit)]


def one_pool(placement: dict[str, Any]) -> list[str]:
    """Each unit needs only one pool, so that the address is not ambiguous."""
    units = placement["roles"]["edge"]
    return [f"{unit['name']} needs one address pool" for unit in units if len(vip_pools(unit)) != 1]


class Ipam:
    """An allocator in memory. Yours sends each call to your IPAM."""

    name = "ipam"
    version = "1"

    def __init__(self, *addresses: str) -> None:
        self.addresses = [IPv4Address(address) for address in addresses]
        self.held: dict[str, Allocation] = {}
        self.lock = threading.Lock()

    def _free(self) -> list[IPv4Address]:
        used = {held["address"] for held in self.held.values() if held["status"] != "released"}
        return [address for address in self.addresses if str(address) not in used]

    def candidates(self, query: Query) -> Candidates:
        with self.lock:
            free = self._free()
            return {
                "revision": str(len(self.held)),
                "observed_at": int(time.time()),
                "complete": True,
                "candidates": [{"pool": query["purpose"], "free": len(free)}] if free else [],
            }

    def reserve(self, proposal: Proposal, revision: str, operation: str) -> Allocation:
        with self.lock:
            free = [str(address) for address in self._free()]
            wanted = proposal.get("address") or next(iter(free), None)
            # Hold the address for this operation. It is tentative until the commit of the transaction.
            taken: Allocation = {
                "operation": operation,
                "status": "tentative" if wanted in free else "refused",
                "epoch": 1,
                "scope": proposal["scope"],
                "pool": proposal["pool"],
                "address": wanted,
                "units": proposal["units"],
                "until": proposal.get("until"),
            }
            if taken["status"] == "refused":
                return {**taken, "address": None, "reason": "the address is not free"}
            self.held[operation] = taken
            return taken

    def inspect(self, operation: str) -> Allocation:
        with self.lock:
            missing: Allocation = {
                "operation": operation, "status": "unknown", "epoch": 0, "scope": "", "pool": "", "units": 0,
            }
            return self.held.get(operation, missing)

    def _change(self, held: Allocation, change: dict[str, Any]) -> Allocation:
        with self.lock:
            # The epoch goes up with each change. Refuse a caller that has an old copy.
            if self.held[held["operation"]]["epoch"] != held["epoch"]:
                raise ExtensionError("acme.ipam.epoch", "the allocation changed", class_="stale", delivery="answered")
            now: Allocation = {**held, **change, "epoch": held["epoch"] + 1}  # type: ignore[typeddict-item]
            self.held[held["operation"]] = now
            return now

    def renew(self, held: Allocation, until: int) -> Allocation:
        return self._change(held, {"until": until})

    def commit(self, held: Allocation, binding: Binding) -> Allocation:
        return self._change(held, {"status": "committed", "until": None})

    def release(self, held: Allocation, proof: Proof) -> Allocation:
        return self._change(held, {"status": "released"})


class AcmeNames:
    """``VS_<application>_<address>``, in the folder of the placement."""

    version = "acme-3"
    prefixes = {"ltm/virtual": "VS", "ltm/pool": "PL"}

    def render(self, request: NameRequest) -> ProposedName | None:
        prefix = self.prefixes.get(request["kind"])
        if prefix is None:
            return None
        address = request["facts"]["address"]
        leaf = f"{prefix}_{request['application'].upper()}_{address.replace('.', '_')}"
        return {
            "path": f"{request.get('folder', '/Common')}/{leaf}",
            "rule": prefix,
            "explanation": f"the application and {address}",
        }


def main(commit: bool) -> None:
    # Make a simulated device that has a pool and a virtual server.
    device = FixtureDevice.with_pool("/P/old", [("/P/web1:8443", 1)])
    device.add_listener("/P/web", "198.51.100.1:443")
    with TemporaryDirectory() as journal:
        # Register the allocator. The journal records which addresses each run holds.
        providers = Providers.journal(Path(journal)).allocator(Ipam("192.0.2.10", "192.0.2.11"))
        adaptor = Adaptor.open({"edge-2": RestDriver(Connection.exchange(device))}, providers)
        edge = adaptor.device("edge-2")
        # A person made this virtual server. Adopt it, so that the library can change it.
        edge.adopt([edge.key("ltm/virtual", "/P/web")], owner="payments", managed=[], actor="you", approval="CHG-1")

        # Read the estate with the two functions, and select a unit for the application.
        estate = EstateDefinition.loads(ESTATE, functions=[has_pool, one_pool])
        placement = estate.snapshot().place("checkout", "edge")
        labels = vip_pools(placement["roles"]["edge"][0])[0]["labels"]

        # Ask the allocator which address pools have a free address.
        allocations = adaptor.allocations("ipam")
        query: Query = {"scope": labels["scope"], "purpose": labels["purpose"], "family": "v4", "limit": 1}
        found = allocations.candidates(query)
        # Reserve one address for ten minutes.
        proposal: Proposal = {
            "id": "checkout/web/v4",
            "scope": query["scope"],
            "pool": found["candidates"][0]["pool"],
            "purpose": query["purpose"],
            "family": "v4",
            "units": 1,
            "until": int(time.time()) + 600,
        }
        held = allocations.reserve("release-1", proposal, found["revision"])
        assert held["allocation"] is not None
        address = held["allocation"]["address"]
        assert address is not None
        print("reserved", address)

        # Make a name for each object. The adopted virtual server keeps the name that it has.
        names = names_for_placement(
            WORKLOAD, placement, AUTHORITIES, AcmeNames(),
            facts={component: {"address": address} for component in ("web", "backend")},
            bound=[adopted("web", "edge-2", "ltm/virtual", "/P/web")],
        )
        for name in names:
            print(name["kind"], name["path"])

        # Put the application and the address into one transaction.
        tx = Estate(adaptor).transaction("release-1", Stage("edge", ["edge-2"]))
        tx.use_placement(
            WORKLOAD, placement, AUTHORITIES, names=names, values={"web.destination": f"{address}:443"},
        )
        # Bind the address to the virtual server. The commit makes the allocation permanent.
        tx.use_allocation(
            held["id"], {"objects": [{"authority": "edge-2", "kind": "ltm/virtual", "name": "/P/web"}]},
        )
        # Show if the device can take the change. Commit it only with --commit.
        print("ready", tx.preview()["edge-2"].is_ready())
        if commit:
            tx.commit()
        print("serves", device.destination("/P/web"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Extend an estate with your own rules")
    parser.add_argument("--commit", action="store_true", help="commit the stage on the simulated device")
    main(parser.parse_args().commit)
