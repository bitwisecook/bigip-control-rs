# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import json
from pathlib import Path
import unittest

from f5orchestrator import application, drivers, estate
from f5orchestrator.adaptor import DriverError, ObjectId, ObjectKind, Observation, ObservationState
from f5orchestrator.model import ObjectPath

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

    def test_deploy_fixture_and_reject_connected_mutation(self):
        backend = estate.FixtureBackend(
            observed=self.observed,
            reject=ObjectId(**self.manifest["publication"]),
        )
        self.assertTrue(estate.check_deployment(self.manifest, backend).ready)
        result = estate.deploy(self.manifest, backend)
        self.assertEqual(result.mode, "rolled_back")
        self.assertEqual(result.pending, [])
        self.assertEqual(
            [write.object for write in result.writes if write.restoring],
            [write.object for write in reversed(result.writes) if write.applied and not write.restoring],
        )

        connections = {"east": drivers.SCF(EXAMPLES / "checkout.scf")}
        check = estate.check_deployment(self.manifest, connections)
        self.assertFalse(check.ready)
        self.assertTrue(any("live connection" in blocker.reason for blocker in check.blockers))
        with self.assertRaises(DriverError) as error:
            estate.deploy(self.manifest, connections)
        self.assertEqual(error.exception.classification, "deployment_blocked")

    def test_archive_preview_blocks_unbound_dns_authority(self):
        result = estate.preview_with_drivers(
            self.manifest, connections={"east": drivers.SCF(EXAMPLES / "checkout.scf")}
        )
        self.assertEqual(len(result["diagnostics"]), 3)
        self.assertEqual(result["steps"][-1]["action"], "blocked")

    def test_estate_and_release_have_typed_results(self):
        target = estate.FixtureBackend(observed=self.observed)
        deployment = estate.Estate(self.manifest, target)
        publication = deployment.preview().steps[-1].id
        self.assertIs(publication.kind, ObjectKind.WIDE_IP)
        self.assertIsInstance(publication.path, ObjectPath)
        self.assertEqual(publication.path.folder, "/Common")
        self.assertTrue(deployment.check().ready)
        self.assertEqual(deployment.deploy().mode, "complete")

        release = json.loads((EXAMPLES / "checkout-two-site-release.json").read_text())
        plan = application.plan(release)
        self.assertEqual(len(plan.stages), 2)
        self.assertTrue(plan.stages[-1].promotion)
        allocation = plan.stages[0].allocations["east"]
        self.assertIs(allocation.ingress.kind, ObjectKind.VIRTUAL)
        self.assertEqual(allocation.after[-1].target.path.name, "checkout-green")
        self.assertEqual(sum(target.basis_points for target in allocation.after), 10_000)

        def identity(value):
            return ObjectId(value["authority"], value["partition"], ObjectKind(value["kind"]), value["name"])

        typed_release = application.Release(
            release["topology"], release["blue_revision"], release["green_revision"],
            {name: application.Ingress(**{key: identity(value) for key, value in ingress.items()})
             for name, ingress in release["ingress"].items()},
            application.Canary(release["rollout"]["stages"]),
        )
        rehearsal = application.rehearse(typed_release)
        self.assertEqual(rehearsal.weights("east").green, 0)
        rehearsal.apply()
        self.assertEqual(rehearsal.weights("east").green, 500)
        rehearsal.rollback()
        self.assertEqual(rehearsal.weights("east").green, 0)

    def test_unqualified_authority_name_stays_a_name(self):
        plan = self.manifest
        name = "checkout.example.net"
        plan["publication"]["name"] = name
        plan["objects"][-1]["id"]["name"] = name
        result = estate.Estate(plan, estate.FixtureBackend()).preview()
        self.assertEqual(result.steps[-1].id.name, name)
        self.assertIsNone(result.steps[-1].id.path)
        self.assertIsNone(ObjectId("east", "Common", ObjectKind.POOL, "/Tenant/backend").path)

    def test_native_rest_inspection_rejects_writes_before_connecting(self):
        driver = drivers.IControlRest("test.invalid", "reader", "fixture")
        with self.assertRaisesRegex(RuntimeError, "unknown variant"):
            estate.inspect_rest(driver, "POST", "/mgmt/tm/ltm/virtual")
