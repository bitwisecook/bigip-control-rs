# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import json
import tarfile
import tempfile
from pathlib import Path
import unittest

from bigip_control import ArchiveDriver, Connection, RestDriver, TmshDriver
from bigip_control import application, transport, estate
from bigip_control.adaptor import DriverError, ObjectId, Observation, ObservationState
from bigip_control.driver.rest import Response
from bigip_control.model import ObjectPath

ESTATE = Path(__file__).resolve().parents[4] / "fixtures/estate"


class EstateTests(unittest.TestCase):
    def setUp(self):
        fixture = json.loads((ESTATE / "checkout-rehearsal.json").read_text())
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
        self.assertEqual(result.writes[-1].object.kind, "gtm/wideip/a")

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

        connections = {"east": ArchiveDriver(Connection.file(ESTATE / "checkout.scf"))}
        check = estate.check_deployment(self.manifest, connections)
        self.assertFalse(check.ready)
        self.assertTrue(any("live connection" in blocker.reason for blocker in check.blockers))
        with self.assertRaises(DriverError) as error:
            estate.deploy(self.manifest, connections)
        self.assertEqual(error.exception.code, "bigip.deploy.blocked")

    def test_archive_preview_blocks_unbound_dns_authority(self):
        connections = {"east": ArchiveDriver(Connection.file(ESTATE / "checkout.scf"))}
        result = estate.preview_with_drivers(self.manifest, connections=connections)
        self.assertEqual(len(result["diagnostics"]), 3)
        self.assertEqual(result["steps"][-1]["action"], "blocked")
        for diagnostic in estate.Estate(self.manifest, connections).preview().diagnostics:
            self.assertIsInstance(diagnostic, estate.ReadDiagnostic)
            self.assertEqual(diagnostic.code, "bigip.read.failed")
            self.assertEqual(diagnostic.classification, "unsupported")
            self.assertEqual(diagnostic.delivery, "not-sent")

    def test_connected_preview_reads_through_canonical_tmsh_driver(self):
        stanzas = (ESTATE / "checkout.scf").read_text().split("\n}\n")
        responses = {text.split(" {", 1)[0].strip(): text for text in stanzas if text.strip()}
        queries = []
        self.manifest["authorities"]["east"] = {
            "kind": "ltm", "writer": "machineId:east-a", "members": ["machineId:east-a"],
        }

        class Device(transport.Exchange):
            def send(self, request):
                if request.target == "/mgmt/tm/sys/version":
                    body = {"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                    }}}}}
                elif request.target == "/mgmt/tm/cm/device":
                    body = {"items": [{"selfDevice": True, "machineId": "east-a"}]}
                else:
                    args = json.loads(request.content)["utilCmdArgs"]
                    header = next(header for header in responses if header in args)
                    queries.append(header)
                    body = {
                        "kind": "tm:util:bash:runstate", "command": "run",
                        "commandResult": responses[header] + "\n}\n\n__bigip_shell_status=0\n",
                    }
                return Response(200, (("Content-Type", "application/json"),), json.dumps(body).encode())

        shell = Connection.shell_over_rest(Connection.exchange(Device()))
        result = estate.preview_with_drivers(self.manifest, connections={"east": TmshDriver(shell)})
        self.assertEqual(len(result["diagnostics"]), 3)
        self.assertEqual(len(set(queries)), 3)
        self.assertEqual(result["steps"][-1]["action"], "blocked")

    def test_connected_preview_reads_through_canonical_rest_driver(self):
        self.manifest["authorities"]["east"] = {
            "kind": "ltm", "writer": "machineId:east-a", "members": ["machineId:east-a"],
        }
        paths = {
            "/mgmt/tm/ltm/monitor/tcp/~Common~checkout-tcp": {
                "kind": "tm:ltm:monitor:tcp:tcpstate", "fullPath": "/Common/checkout-tcp",
                "generation": 4, "interval": 5, "timeout": 16,
            },
            "/mgmt/tm/ltm/pool/~Common~checkout-backend": {
                "kind": "tm:ltm:pool:poolstate", "fullPath": "/Common/checkout-backend",
                "generation": 5, "monitor": "/Common/checkout-tcp",
                "membersReference": {"items": [{
                    "name": "192.0.2.20:8443", "fullPath": "/Common/192.0.2.20:8443",
                    "address": "192.0.2.20",
                }]},
            },
            "/mgmt/tm/ltm/virtual/~Common~checkout": {
                "kind": "tm:ltm:virtual:virtualstate", "fullPath": "/Common/checkout",
                "generation": 6, "destination": "/Common/192.0.2.10:443",
                "pool": "/Common/checkout-backend",
            },
        }
        requests = []

        class Device(transport.Exchange):
            def send(self, request):
                path = request.target.partition("?")[0]
                if path == "/mgmt/tm/sys/version":
                    body = {"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                    }}}}}
                elif path == "/mgmt/tm/cm/device":
                    body = {"items": [{"selfDevice": True, "machineId": "east-a"}]}
                else:
                    requests.append((request.method, path))
                    body = paths[path]
                return Response(200, (("Content-Type", "application/json"),), json.dumps(body).encode())

        driver = RestDriver(Connection.exchange(Device()))
        result = estate.preview_with_drivers(self.manifest, connections={"east": driver})
        self.assertCountEqual(requests, [("GET", path) for path in paths])
        self.assertEqual(len(result["diagnostics"]), 3)
        self.assertEqual(result["steps"][-1]["action"], "blocked")

    def test_qkview_preview_matches_scf(self):
        scf = ESTATE / "checkout.scf"
        expected = estate.preview_with_drivers(
            self.manifest, connections={"east": ArchiveDriver(Connection.file(scf))}
        )
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "snapshot.tar.gz"
            with tarfile.open(path, "w:gz") as archive:
                archive.add(scf, arcname="config/bigip.conf")
            driver = ArchiveDriver(Connection.file(path), format="qkview")
            result = estate.preview_with_drivers(self.manifest, connections={"east": driver})
        self.assertEqual(result["steps"], expected["steps"])
        self.assertEqual(result["diagnostics"], expected["diagnostics"])

    def test_estate_and_release_have_typed_results(self):
        target = estate.FixtureBackend(observed=self.observed)
        deployment = estate.Estate(self.manifest, target)
        publication = deployment.preview().steps[-1].id
        self.assertEqual(publication.kind, "gtm/wideip/a")
        self.assertIsInstance(publication.path, ObjectPath)
        self.assertEqual(publication.path.folder, "/Common")
        self.assertTrue(deployment.check().ready)
        self.assertEqual(deployment.deploy().mode, "complete")

        release = json.loads((ESTATE / "checkout-two-site-release.json").read_text())
        plan = application.plan(release)
        self.assertEqual(len(plan.stages), 2)
        self.assertTrue(plan.stages[-1].promotion)
        allocation = plan.stages[0].allocations["east"]
        self.assertEqual(allocation.ingress.kind, "ltm/virtual")
        self.assertEqual(allocation.after[-1].target.path.name, "checkout-green")
        self.assertEqual(sum(target.basis_points for target in allocation.after), 10_000)

        def identity(value):
            return ObjectId(value["authority"], value["kind"], value["name"])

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
        self.assertIsNone(ObjectId("east", "ltm/pool", "backend").path)
        self.assertEqual(ObjectId("east", "ltm/pool", "/Tenant/backend").partition, "Tenant")

    def test_native_rest_inspection_rejects_writes_before_connecting(self):
        driver = RestDriver(Connection.https("test.invalid", "reader"))
        with self.assertRaisesRegex(RuntimeError, "unknown variant"):
            estate.inspect_rest(driver, "POST", "/mgmt/tm/ltm/virtual")
