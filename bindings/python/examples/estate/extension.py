#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Add an address pool kind, a placement rule, an allocator and names to an estate.

The program uses a simulated device, so it needs no BIG-IP system.
Use --names-only to show how the naming policy preserves existing identities.
Use --reservation-only to renew and reopen a synthetic allocation.
Use --release-only to drain a listener and return its address.
Use --allocation-fault to recover after a simulated lost reply.
Use --placement-only to replay a placement from its saved answers.
Use --allocation-refused to inspect refusal of an address already held.
"""

import argparse
import json
import threading
import time
from ipaddress import IPv4Address
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from bigip_control import (
    Adaptor,
    Allocations,
    BigipError,
    Connection,
    Estate,
    EstateDefinition,
    EstateSnapshot,
    Providers,
    RestDriver,
    Stage,
    names_for_placement,
)
from bigip_control.errors import InDoubtError, InvalidError, RefusedError
from bigip_control.extension import (
    Allocation,
    Allocator,
    Authorities,
    Binding,
    Candidate,
    Candidates,
    Delivery,
    ExtensionError,
    Family,
    Facts,
    Identity,
    NameBinding,
    NameRequest,
    NamingPolicy,
    Object,
    PolicySource,
    Proof,
    ProposedName,
    Proposal,
    Query,
    Reservation,
    adopted,
)
from bigip_control.transport.fixture import FixtureDevice

# This kind is not part of the library. The estate keeps it as an object of the user.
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


# Get the address pools of one unit.
def vip_pools(unit: dict[str, Any]) -> list[dict[str, Any]]:
    return [item for item in unit.get("customs", []) if item["kind"] == VIP_POOL]


# The role uses this function to select units that have an address pool.
def has_pool(part: dict[str, Any]) -> list[str]:
    """Select the units that have an address pool."""
    return [unit["name"] for unit in part["units"] if vip_pools(unit)]


# This rule gives a text for each fault. An empty list tells that the placement is good.
def one_pool(placement: dict[str, Any]) -> list[str]:
    """Each unit needs only one pool, so that the address is not ambiguous."""
    units = placement["roles"]["edge"]
    return [f"{unit['name']} needs one address pool" for unit in units if len(vip_pools(unit)) != 1]


# An allocator gives addresses. This one is in memory, and a real one calls your IPAM system.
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
            # The epoch goes up with each change. An old epoch tells that another program changed
            # the allocation.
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


# This allocator keeps the proof that the library gives with a release.
class ProofRecorder(Ipam):
    proof: Proof | None = None

    def release(self, held: Allocation, proof: Proof) -> Allocation:
        result = super().release(held, proof)
        self.proof = proof
        return result


# This allocator makes the reservation, but its reply is lost.
class ReplyLossIpam(Ipam):
    def __init__(self) -> None:
        super().__init__("192.0.2.10")
        self.operations: list[str] = []
        self.hide_record = True

    def reserve(self, proposal: Proposal, revision: str, operation: str) -> Allocation:
        self.operations.append(operation)
        super().reserve(proposal, revision, operation)
        delivery: Delivery = "maybe-delivered"
        raise ExtensionError("fixture.ipam.reply-lost", "simulated lost reply", class_="unavailable", delivery=delivery)

    def inspect(self, operation: str) -> Allocation:
        if self.hide_record:
            return {"operation": operation, "status": "unknown", "epoch": 0, "scope": "", "pool": "", "units": 0}
        return super().inspect(operation)


# A naming policy makes the names of the objects. The version tells which rules made a name.
class AcmeNames:
    """``VS_<application>_<address>``, in the folder of the placement."""

    version = "acme-3"
    prefixes = {"ltm/virtual": "VS", "ltm/pool": "PL"}

    def render(self, request: NameRequest) -> ProposedName | None:
        return render_name(request, self.prefixes)


def render_name(request: NameRequest, prefixes: dict[str, str]) -> ProposedName | None:
    prefix = prefixes.get(request["kind"])
    # Without a name from this policy, the library uses its own rules.
    if prefix is None:
        return None
    address = request["facts"]["address"]
    leaf = f"{prefix}_{request['application'].upper()}_{address.replace('.', '_')}"
    return {
        "path": f"{request.get('folder', '/Common')}/{leaf}",
        "rule": prefix,
        "explanation": f"the application and {address}",
    }


def show_naming():
    # Select the units, and then ask for the names of the objects there.
    estate = EstateDefinition.loads(ESTATE, functions=[has_pool, one_pool])
    placement = estate.snapshot().place("checkout", "edge")
    authorities: Authorities = AUTHORITIES
    facts: Facts = {name: {"address": "192.0.2.10"} for name in ("web", "backend")}
    policy: NamingPolicy = AcmeNames()
    # One object is already on the device with its own name. The library keeps that name.
    kept: NameBinding = adopted("web", "edge-2", "ltm/virtual", "/P/web")
    names = names_for_placement(WORKLOAD, placement, authorities, policy, facts=facts, bound=[kept])
    proposed = next(name for name in names if name["kind"] == "ltm/pool")
    assert proposed["path"] == "/P/PL_CHECKOUT_192_0_2_10"
    assert isinstance(proposed["source"], dict)
    explanation: PolicySource = proposed["source"]["policy"]
    print(f"Proposed: {proposed['path']} ({explanation['version']}, {explanation['rule']})")
    reported = next(name for name in names if name["kind"] == "ltm/virtual")
    assert reported == kept
    print(f"Adopted: {kept['path']}")
    # Another address and a new version of the policy do not change a name that is recorded.
    revised_facts: Facts = {name: {"address": "192.0.2.11"} for name in ("web", "backend")}
    policy.version = "acme-4"
    assert names_for_placement(WORKLOAD, placement, authorities, policy, facts=revised_facts, bound=names) == names
    print("Repeat: both recorded names preserved")

    # A name in the workload that is different from the recorded name is refused.
    explicit = WORKLOAD.replace("kind: ltm/virtual", "kind: ltm/virtual\n    name: /P/new")
    try:
        names_for_placement(explicit, placement, authorities, policy, facts=facts, bound=names)
    except BigipError as error:
        assert error.code == "bigip.naming.conflict"
        print(f"Rename refused: {error.code}")
    else:
        raise AssertionError("Expected the bound name to remain stable")


def check_reservation():
    simulated = Ipam("192.0.2.10", "192.0.2.11")
    provider: Allocator = simulated
    with TemporaryDirectory() as journal:
        providers = Providers.journal(Path(journal)).allocator(provider)
        with Adaptor.open({}, providers) as adaptor:
            allocations: Allocations = adaptor.allocations(provider.name)
            family: Family = "v4"
            # Ask for free addresses. This reserves nothing.
            query: Query = {"scope": "fixture", "purpose": "public-web", "family": family, "limit": 1}
            snapshot: Candidates = allocations.candidates(query)
            candidate: Candidate = snapshot["candidates"][0]
            assert snapshot["complete"] and not simulated.held and candidate["free"] == 2
            print(f"Candidates: {candidate['free']} free at revision {snapshot['revision']}")

            deadline = int(time.time()) + 600
            # Reserve one address for a limited time. The journal records the reservation first.
            proposal: Proposal = {
                "id": "checkout/web/v4", "scope": query["scope"], "pool": candidate["pool"],
                "purpose": query["purpose"], "family": family, "units": 1, "until": deadline,
            }
            held: Reservation = allocations.reserve("release-1", proposal, snapshot["revision"])
            assert held["allocation"] is not None
            allocation: Allocation = held["allocation"]
            identity: Identity = held["provider"]
            assert held["state"] == "held" and allocation["status"] == "tentative"
            print(f"Hold: {allocation['status']}; {identity['name']} version {identity['version']}; epoch {allocation['epoch']}")
            # Ask for more time. The epoch goes up.
            renewed = allocations.renew(held["id"], deadline + 60)
            assert renewed["allocation"] is not None and renewed["allocation"]["epoch"] == allocation["epoch"] + 1

        with Adaptor.open({}, providers) as adaptor:
            # Open the journal again, as another process does. The same reservation is there.
            reopened = adaptor.allocations(provider.name).check(held["id"])
            assert reopened["id"] == held["id"] and reopened["provider"] == identity
            assert reopened["allocation"] is not None
            assert reopened["allocation"]["operation"] == allocation["operation"] and len(simulated.held) == 1
            print(f"Reopened: epoch {reopened['allocation']['epoch']}; one held operation")


def check_release() -> None:
    # Follow an address to the end of its use.
    simulated = ProofRecorder("192.0.2.10")
    device = FixtureDevice.with_pool("/P/old", [("/P/web1:8443", 1)])
    device.add_listener("/P/web", "192.0.2.10:443")
    with TemporaryDirectory() as journal:
        drivers = {"edge-2": RestDriver(Connection.exchange(device))}
        providers = Providers.journal(Path(journal)).allocator(simulated)
        with Adaptor.open(drivers, providers) as adaptor:
            edge = adaptor.device("edge-2")
            key = edge.key("ltm/virtual", "/P/web")
            # Claim the virtual server for the owner "payments".
            edge.adopt([key], owner="payments", managed=[], actor="fixture", approval="fixture only")
            allocations = adaptor.allocations(simulated.name)
            query: Query = {"scope": "fixture", "purpose": "public-web", "family": "v4", "limit": 1}
            candidates = allocations.candidates(query)
            proposal: Proposal = {
                "id": "checkout/web/v4", "scope": query["scope"], "pool": candidates["candidates"][0]["pool"],
                "purpose": query["purpose"], "family": "v4", "units": 1, "until": int(time.time()) + 600,
            }
            held = allocations.reserve("release-1", proposal, candidates["revision"])
            listener: Object = {"authority": "edge-2", "kind": "ltm/virtual", "name": "/P/web"}
            binding: Binding = {"objects": [listener]}
            # Commit the address, and record the object that uses it.
            active = allocations.commit(held["id"], binding)
            assert active["allocation"] is not None and active["allocation"]["status"] == "committed"
            print(f"Binding: committed for {listener['name']}")

            # Stop the traffic of the virtual server. The library then sees that no connection is
            # open.
            device.set_listener("/P/web", False, [0, 0])
            evidence = allocations.drain(held["id"])
            assert len(evidence["drained"]) == 1
            try:
                # The configuration still uses the address, so the release is refused.
                allocations.release(held["id"])
            except BigipError as error:
                assert error.code == "bigip.allocation.in-use" and simulated.proof is None
                print(f"Release refused while configured: {error.code}")
            else:
                raise AssertionError("Expected release to refuse the address still in use")

            # Move the virtual server to another address.
            change = edge.transaction("move-off-address", owner="payments")
            change.set(key, ["destination"], "198.51.100.1:443")
            change.load()
            assert change.commit().committed
            # Now the release is permitted. The allocator gets the proof with it.
            result = allocations.release(held["id"])
            proof: Proof | None = simulated.proof
            assert proof is not None and proof["unused"] == [listener]
            assert proof["drained"] == evidence["drained"] and result["state"] == "released"
            print(f"Release: {result['state']}; one drained and unused listener")


def check_uncertain_allocation() -> None:
    # Reserve an address through the allocator that loses its reply.
    simulated = ReplyLossIpam()
    with TemporaryDirectory() as journal:
        providers = Providers.journal(Path(journal)).allocator(simulated)
        proposal: Proposal = {
            "id": "checkout/web/v4", "scope": "fixture", "pool": "public-web", "purpose": "public-web",
            "family": "v4", "units": 1, "until": int(time.time()) + 600,
        }
        with Adaptor.open({}, providers) as adaptor:
            allocations = adaptor.allocations(simulated.name)
            query: Query = {"scope": "fixture", "purpose": "public-web", "family": "v4", "limit": 1}
            revision = allocations.candidates(query)["revision"]
            try:
                # The program cannot know the result, so the error says "maybe-delivered".
                allocations.reserve("release-1", proposal, revision)
            except InDoubtError as error:
                assert error.delivery == "maybe-delivered"
                print(f"Synthetic reply loss: {error.delivery}")
            else:
                raise AssertionError("Expected an uncertain reservation")

        # The allocator can now give its record.
        simulated.hide_record = False
        with Adaptor.open({}, providers) as adaptor:
            allocations = adaptor.allocations(simulated.name)
            # Make the same request again. The library finds the first reservation and does not
            # make a second one.
            record = allocations.reserve("release-1", proposal, revision)
            assert record["state"] == "held" and simulated.operations == [record["id"]]
            print("Reopened: first reservation found; one external reserve call")


# This function fails if the library calls it. The saved answers must be sufficient.
def replay_guard(function):
    def unexpected(*_arguments):
        raise AssertionError(f"Replay called {function.__name__}")

    unexpected.__name__ = function.__name__
    return unexpected


def inspect_placement() -> None:
    functions = [has_pool, one_pool]
    definition = EstateDefinition.loads(ESTATE, functions=functions)
    snapshot: EstateSnapshot = definition.snapshot()
    # Find the object of the user in the estate.
    custom, = snapshot.customs(VIP_POOL)
    assert custom["name"] == "web"
    print(f"Custom kind: {custom['kind']} {custom['name']}")

    labels = {"site": "west"}
    # Only the unit in the west has an address pool, so the library selects it.
    placement = snapshot.place("checkout", "edge", labels=labels)
    unit, = placement["roles"]["edge"]
    assert (unit["name"], unit["folder"]) == ("edge-2", "/P")
    print(f"Placement: {unit['name']} in {unit['folder']}")

    text = definition.dumps()
    # Save the answers of the functions with the estate.
    saved_answers = json.loads(json.dumps(snapshot.answers()))
    assert saved_answers
    guards = [replay_guard(function) for function in functions]
    restored = EstateDefinition.loads(text, functions=guards)
    # Load the estate again with the saved answers. The placement is the same.
    reopened = restored.snapshot(answers=saved_answers)
    assert reopened.place("checkout", "edge", labels=labels) == placement
    print("Replayed: same placement using saved answers")

    selected_change = {"unit": "edge-2", "action": "modify", "kind": "ltm pool", "path": "/P/service"}
    # A change on the selected unit is good. A change on another unit is refused.
    reopened.check(placement, [selected_change])
    try:
        reopened.check(placement, [{**selected_change, "unit": "edge-1"}])
    except InvalidError as error:
        assert error.code == "bigip.estate.violations" and "edge-1 is not in the placement" in error.message
        print(f"Unplaced change refused: {error.code}")
    else:
        raise AssertionError("Expected the placement check to refuse edge-1")


def check_refused_allocation() -> None:
    # This pool has one address only.
    simulated = Ipam("192.0.2.10")
    with TemporaryDirectory() as journal:
        providers = Providers.journal(Path(journal)).allocator(simulated)
        with Adaptor.open({}, providers) as adaptor:
            allocations = adaptor.allocations(simulated.name)
            query: Query = {"scope": "fixture", "purpose": "public-web", "family": "v4", "limit": 1}
            revision = allocations.candidates(query)["revision"]
            proposal: Proposal = {
                "id": "checkout/web/v4", "scope": "fixture", "pool": "public-web", "purpose": "public-web",
                "family": "v4", "units": 1, "address": "192.0.2.10",
            }
            held = allocations.reserve("release-1", proposal, revision)
            assert held["allocation"] is not None and held["allocation"]["status"] == "tentative"
            latest = allocations.candidates(query)
            try:
                # The second request gets a refusal, and the first reservation stays.
                allocations.reserve("release-2", {**proposal, "id": "reporting/web/v4"}, latest["revision"])
            except RefusedError as error:
                assert error.code == "bigip.allocation.refused" and not error.retryable()
                assert error.step is not None and error.step.startswith("allocation-")
                assert len(simulated.held) == 1
                print(f"Allocation refused: {error.code}; original hold retained")
            else:
                raise AssertionError("Expected refusal of the occupied address")


# This function joins all the parts: placement, address, names and change.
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
        # The virtual server is already there, so claim it first.
        edge.adopt([edge.key("ltm/virtual", "/P/web")], owner="payments", managed=[], actor="you", approval="CHG-1")

        # Read the estate with the two functions, and select a unit for the application.
        estate = EstateDefinition.loads(ESTATE, functions=[has_pool, one_pool])
        placement = estate.snapshot().place("checkout", "edge")
        labels = vip_pools(placement["roles"]["edge"][0])[0]["labels"]

        # Ask the allocator which address pools have a free address.
        allocations = adaptor.allocations("ipam")
        query: Query = {"scope": labels["scope"], "purpose": labels["purpose"], "family": "v4", "limit": 1}
        # Ask for an address with the labels of the address pool, and reserve it.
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
        # Make the names with the address as a fact.
        names = names_for_placement(
            WORKLOAD, placement, AUTHORITIES, AcmeNames(),
            facts={component: {"address": address} for component in ("web", "backend")},
            bound=[adopted("web", "edge-2", "ltm/virtual", "/P/web")],
        )
        for name in names:
            print(name["kind"], name["path"])

        # Put the application and the address into one transaction.
        # Make one change for the unit, with the placement and the names.
        tx = Estate(adaptor).transaction("release-1", Stage("edge", ["edge-2"]))
        tx.use_placement(
            WORKLOAD, placement, AUTHORITIES, names=names, values={"web.destination": f"{address}:443"},
        )
        # Bind the address to the virtual server. The commit makes the allocation permanent.
        # Bind the address to the change. The commit of the change also commits the address.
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
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--commit", action="store_true", help="commit the stage on the simulated device")
    modes.add_argument("--names-only", action="store_true", help="show local proposed and recorded names")
    modes.add_argument("--reservation-only", action="store_true", help="show a reservation and its journal record")
    modes.add_argument("--release-only", action="store_true", help="drain the listener and release its address")
    modes.add_argument("--allocation-fault", action="store_true", help="recover an allocation after a lost reply")
    modes.add_argument("--placement-only", action="store_true", help="replay an estate placement from saved answers")
    modes.add_argument("--allocation-refused", action="store_true", help="inspect refusal of an address already held")
    args = parser.parse_args()
    if args.names_only:
        show_naming()
    elif args.reservation_only:
        check_reservation()
    elif args.release_only:
        check_release()
    elif args.allocation_fault:
        check_uncertain_allocation()
    elif args.placement_only:
        inspect_placement()
    elif args.allocation_refused:
        check_refused_allocation()
    else:
        main(args.commit)
