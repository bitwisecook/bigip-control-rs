# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import hashlib
import json
import os
import unittest
from dataclasses import FrozenInstanceError, replace
from pathlib import Path

from bigip_control.errors import InvalidError
from bigip_control.tls_rollout import (
    ConfiguredInventory,
    ConfiguredSelection,
    HandshakeProof,
    LeafIdentity,
    RequiredSelection,
    Rollout,
    ScopeHold,
    SelectionStatus,
    Selector,
    ServingPath,
    verify_rollout,
)

_FIXTURES = Path(os.environ.get("BIGIP_FIXTURES", Path(__file__).resolve().parents[4] / "fixtures"))
_NAME = "checkout.fixture.example"


def digest(value: str) -> str:
    return hashlib.sha256(value.encode()).hexdigest()


def leaf(serial: str) -> LeafIdentity:
    # The published records contain serials. Digests and trust details are fixture values.
    return LeafIdentity(serial, digest(serial))


def path(row: dict) -> ServingPath:
    return ServingPath(
        row["device_id"],
        row["virtual_server"],
        Selector.DEFAULT_PROFILE if row["selector"] == "no-sni" else Selector(row["selector"]),
        selector_object="/Common/fixture" if row["selector"] == "irule" else None,
        server_name=None if row["selector"] == "no-sni" else _NAME,
    )


class FleetTLSRolloutTest(unittest.TestCase):
    def test_published_replays_hold_on_the_served_leaf_then_verify(self):
        for name in ("fleet-renewal-evidence.json", "fleet-default-sni-evidence.json"):
            with self.subTest(evidence=name):
                record = json.loads((_FIXTURES / "tls" / name).read_text())
                generation = record["replacement_serial"]
                trust = digest("fixture trust policy")
                scope = record["held"]["coverage"]["inventory_revision"].removeprefix("scope-v1:")
                request = Rollout(
                    generation,
                    scope,
                    leaf(generation),
                    min(row["observed_at"] for row in record["held"]["proofs"]),
                    max(row["observed_at"] for row in record["verified"]["proofs"]) + 1,
                    120,
                    tuple(
                        RequiredSelection(path(row), digest(row["selector"]), _NAME, trust)
                        for row in record["initial_selectors"]
                    ),
                )
                for stage in (record["held"], record["verified"]):
                    rows = stage["proofs"]
                    revision = stage["coverage"]["inventory_revision"].removeprefix("scope-v1:")
                    now = max(row["observed_at"] for row in rows)
                    inventory = ConfiguredInventory(
                        revision, True, tuple(
                            ConfiguredSelection(
                                path(row["selector"]), row["observed_at"],
                                digest(row["selector"]["selector"]), leaf(row["configured_serial"]),
                            )
                            for row in rows
                        ),
                    )
                    proofs = [
                        HandshakeProof(
                            generation, revision, path(row["selector"]), row["observed_at"], True, True,
                            leaf=leaf(row["served_serial"]), selector_digest=digest(row["selector"]["selector"]),
                            serving_member=row["selector"]["device_id"], trust_revision=trust, verified_name=_NAME,
                        )
                        for row in rows
                    ]
                    report = verify_rollout(request, inventory, proofs, now)
                    self.assertEqual(report.complete, stage["complete"])
                    self.assertEqual(report.generation, generation)
                    self.assertEqual(report.reviewed_scope_revision, scope)
                    self.assertEqual(report.observed_scope_revision, revision)
                    self.assertEqual(report.evaluated_at, now)
                    self.assertEqual(report.scope_holds, ())
                    self.assertEqual(
                        tuple(row.path for row in report.selections),
                        tuple(row.path for row in request.required),
                    )
                    mismatched = {path(row) for row in stage["coverage"]["mismatched"]}
                    self.assertEqual(
                        {row.path for row in report.selections if row.status is SelectionStatus.WRONG_SERVED_LEAF},
                        mismatched,
                    )
                    self.assertTrue(all(
                        row.status is SelectionStatus.VERIFIED
                        for row in report.selections if row.path not in mismatched
                    ))

    def test_owned_holds_and_typed_argument_errors(self):
        now = 9_007_199_254_740_993
        scope, selector, trust = digest("scope"), digest("selector"), digest("ca")
        selection = ServingPath("east-a", "/Fixture/site", Selector.DEFAULT_PROFILE)
        expected = leaf("abcd")
        request = Rollout("renewal", scope, expected, now - 1, now + 1, 2, (
            RequiredSelection(selection, selector, _NAME, trust),
        ))
        inventory = ConfiguredInventory(scope, False, (
            ConfiguredSelection(selection, now, selector, expected),
        ))
        report = verify_rollout(request, inventory, [], now)
        self.assertFalse(report.complete)
        self.assertEqual(report.evaluated_at, now)
        self.assertEqual(report.scope_holds, (ScopeHold.INCOMPLETE_INVENTORY,))
        row, = report.selections
        self.assertEqual(row.path, selection)
        self.assertIsNone(row.path.server_name)
        self.assertIs(row.status, SelectionStatus.MISSING_HANDSHAKE)
        with self.assertRaises(FrozenInstanceError):
            report.complete = True
        with self.assertRaises(InvalidError) as raised:
            verify_rollout(replace(request, scope_revision="malformed"), inventory, [], now)
        self.assertEqual(raised.exception.code, "bigip.python.tls-rollout.argument")
        invalid_path = replace(selection, listener="relative")
        with self.assertRaises(InvalidError):
            verify_rollout(request, replace(inventory, selections=(
                ConfiguredSelection(invalid_path, now, selector, expected),
            )), [], now)
