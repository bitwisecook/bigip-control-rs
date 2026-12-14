# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Run the shared operations, or inspect typed graphs and rehearse a rollout."""

import argparse
import ipaddress
import json
from pathlib import Path

from f5orchestrator import FixtureRollout, Graph, invoke

ROOT = Path(__file__).resolve().parents[2]


def typed_examples():
    snapshot = Path(__file__).with_name("checkout.scf")
    graph = Graph.from_archive(snapshot, format="scf", authority="east")
    virtual = graph.virtual_server("/Common/checkout")
    assert isinstance(virtual.destination.address, ipaddress.IPv6Address)
    assert virtual.destination.route_domain == 7
    for link in graph.pool_links(virtual):
        print(link.parent.path, link.parent_prop, link.target.path)

    manifest = ROOT / "docs/design/f5/examples/checkout-two-site-release.json"
    rollout = FixtureRollout.from_json(manifest.read_text())
    rollout.apply()
    assert rollout.weights("east").green == 500
    failed = rollout.apply(reject_site="west")
    assert failed.failure and not failed.pending
    assert rollout.weights("east").green == 500
    assert rollout.weights("west").green == 0
    print(failed.failure)

    successful = FixtureRollout.from_json(manifest.read_text())
    successful.apply()
    successful.apply()
    for site in ("east", "west"):
        assert successful.weights(site).green == 10_000
    print("Both sites promoted to green")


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
