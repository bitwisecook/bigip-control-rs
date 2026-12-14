# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import json
from pathlib import Path
import unittest

from f5orchestrator import drivers, estate
from f5orchestrator.adaptor import ObjectId, ObjectKind, Observation, ObservationState

EXAMPLES = Path(__file__).resolve().parents[3] / "docs" / "design" / "f5" / "examples"


class EstateTests(unittest.TestCase):
    def setUp(self):
        fixture = json.loads((EXAMPLES / "checkout-rehearsal.json").read_text())
        self.manifest = fixture["manifest"]
        self.observed = [
            estate.ObservedObject(
                ObjectId(**item["id"]),
                Observation(ObservationState.VERSIONED_ABSENT, item["observation"]["revision"]),
            )
            for item in fixture["observed"]
        ]

    def test_publication_and_compensation(self):
        result = estate.rehearse(self.manifest, observed=self.observed)
        self.assertEqual(result.mode, "complete")
        self.assertEqual(len(result.writes), 6)
        self.assertIs(result.writes[-1].object.kind, ObjectKind.WIDE_IP)

        rejected = estate.rehearse(
            self.manifest,
            observed=self.observed,
            reject=ObjectId(**self.manifest["publication"]),
        )
        self.assertEqual(rejected.mode, "rolled_back")
        self.assertTrue(rejected.failure)
        self.assertEqual(rejected.pending, [])
        self.assertEqual(
            [write.object for write in rejected.writes if write.restoring],
            [write.object for write in reversed(rejected.writes) if write.applied and not write.restoring],
        )
        self.assertTrue(
            all(item.observation.state is ObservationState.VERSIONED_ABSENT for item in rejected.observed)
        )

    def test_archive_preview_blocks_unbound_dns_authority(self):
        result = estate.preview_with_drivers(
            self.manifest, connections={"east": drivers.SCF(EXAMPLES / "checkout.scf")}
        )
        self.assertEqual(len(result["diagnostics"]), 3)
        self.assertEqual(result["steps"][-1]["action"], "blocked")

    def test_native_rest_inspection_rejects_writes_before_connecting(self):
        driver = drivers.IControlRest("test.invalid", "reader", "fixture")
        with self.assertRaisesRegex(RuntimeError, "unknown variant"):
            estate.inspect_rest(driver, "POST", "/mgmt/tm/ltm/virtual")
