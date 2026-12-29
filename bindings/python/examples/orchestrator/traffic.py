#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Release a revision on two peers, with a strategy and a traffic control of the program.

The program uses simulated devices, so it needs no BIG-IP system.
"""

from bigip_control import (
    Adaptor, Connection, Estate, EstateTransaction, Key, Observation,
    RestDriver, Stage, Transaction, pool,
)
from bigip_control.release import (
    FULL, ReleaseRecord, ReleaseView, Scope, Share, StageIntent, Strategy,
    TrafficControl, TrafficScopes, TrafficStage, traffic_stages,
)
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/release"
BLUE, GREEN = "/P/blue:8443", "/P/green:8443"
PEERS = ["lb-a", "lb-b"]
# A device reports the session of an enabled member as `monitor-enabled` when its pool has a monitor.
IN_USE = ("user-enabled", "monitor-enabled")


class Ratios:
    """Moves traffic with the ratios of two pool members.

    A member without a share is disabled, because a ratio cannot be zero.
    """

    version = "acme/ratios-1"

    # Name the objects that hold the traffic of a scope. The library reads them before each stage.
    def resources(self, scope: str, authority: str) -> list[Key]:
        return [pool(POOL)]

    # Write the share of green into the transaction. The transaction changes the device later.
    def edit(self, scope: str, authority: str, green: int, tx: Transaction) -> None:
        for name, share in ((BLUE, FULL - green), (GREEN, green)):
            session = "user-enabled" if share else "user-disabled"
            tx.set(pool(POOL), ["members", name, "session"], session)
            if share:
                tx.set(pool(POOL), ["members", name, "ratio"], share // 100)

    # Read the share of green from the device, so that the library can check the result.
    # Return None if the device does not show it.
    def share(self, scope: str, authority: str, found: list[Observation]) -> int | None:
        if not found:
            return None
        weights = []
        for name in (BLUE, GREEN):
            member = found[0].parts[name]
            ratio, session = member.field("ratio").value, member.field("session").value
            if not isinstance(ratio, int):
                return None
            weights.append(ratio if session in IN_USE else 0)
        return weights[1] * FULL // max(sum(weights), 1)


def canary_and_back(view: ReleaseView) -> list[StageIntent]:
    """A small canary, one step back to compare, then all."""
    scopes = [name for name, scope in view["scopes"].items() if "excluded" not in scope]
    return [
        {"name": name, "green": dict.fromkeys(scopes, share)}
        for name, share in (("canary", 1_000), ("back", 0), ("all", FULL))
    ]


def device() -> FixtureDevice:
    """A device on which blue has all the traffic."""
    device = FixtureDevice.with_pool(POOL, [(BLUE, 100), (GREEN, 1)])
    device.operator_edit(POOL, GREEN, session="user-disabled")
    return device


def release_view() -> ReleaseView:
    edge: Scope = {"granularity": 100}
    dns: Scope = {"excluded": "the two revisions have one address"}
    return {
        "application": "checkout",
        "blue_revision": "v1",
        "green_revision": "v2",
        "scopes": {"dns": dns, "edge": edge},
    }


def plan_release(view: ReleaseView) -> list[TrafficStage]:
    strategy: Strategy = canary_and_back
    stages = traffic_stages(view, strategy)
    first: Share = stages[0]["shares"]["edge"]
    assert first == {"before": 0, "after": 1_000}
    assert stages[-1]["promotion"]
    return stages


def apply_stage(estate: Estate, stage: TrafficStage, scopes: TrafficScopes) -> None:
    transaction: EstateTransaction = estate.transaction("checkout-v2", Stage(stage["name"], PEERS))
    control: TrafficControl = Ratios()
    transaction.use_traffic_stage(stage, scopes, control)
    transaction.commit()
    record: ReleaseRecord | None = estate.status(transaction.id).release_stage
    assert record == {
        "number": stage["number"], "control": control.version, "shares": stage["shares"],
    }


def main() -> None:
    peers = {name: device() for name in PEERS}
    drivers = {name: RestDriver(Connection.exchange(peer)) for name, peer in peers.items()}
    stages = plan_release(release_view())
    assert all(not peer.log for peer in peers.values())
    with Adaptor.open(drivers) as adaptor:
        estate = Estate(adaptor).parallel(2)
        for stage in stages:
            apply_stage(estate, stage, {"edge": PEERS})
            for name, peer in peers.items():
                print(stage["name"], name, *(f"{m[0]} {m[1]} {m[2]}" for m in peer.members(POOL)))


if __name__ == "__main__":
    main()
