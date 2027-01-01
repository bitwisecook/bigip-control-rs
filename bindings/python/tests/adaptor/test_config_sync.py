# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The reads and the reviewed push of a device group, as typed results."""

import json
import tempfile
import unittest
from dataclasses import asdict, replace

from bigip_control import Adaptor, Connection, Estate, Providers, TmshDriver
from bigip_control.config_sync import ConfigSyncIntent, ConfigSyncReservation, ConfigSyncRevision, ConfigSyncTarget
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request

GROUP = "/Common/pair"
NEW = ConfigSyncRevision(originator="/Common/a", id=9, device_data_id=7, timestamp=7721504115610505324)
OLD = replace(NEW, id=8, timestamp=NEW.timestamp - 1)
TARGET = ConfigSyncTarget(group=GROUP, peers={"a": "/Common/a", "b": "/Common/b"}, expected=NEW)


class Peer(Exchange):
    """One device of the pair, with the commit that each device has."""

    verifies_tls = True

    def __init__(self, name: str, other: ConfigSyncRevision) -> None:
        self.name = name
        self.revisions = {"/Common/a": NEW, "/Common/b": other}

    def send(self, request: Request) -> Response:
        assert (request.method, request.target) == ("POST", "/mgmt/tm/util/bash")
        report = {
            "groups": f"cm device-group {GROUP} {{\n auto-sync disabled\n full-load-on-sync false\n"
            " type sync-failover\n devices {\n /Common/a { }\n /Common/b { }\n }\n}",
            "devices": f"cm device /Common/{self.name} {{\n self-device true\n}}\n",
            "rows": [
                {"group": GROUP, "device": device, "revision": asdict(revision)}
                for device, revision in self.revisions.items()
            ],
        }
        output = json.dumps(report) + "\n\n__bigip_shell_status=0\n\n__bigip_shell_status=0\n"
        body = {"kind": "tm:util:bash:runstate", "commandResult": output}
        return Response(200, (), json.dumps(body).encode())


class ConfigSyncTest(unittest.TestCase):
    def pair(self, other: ConfigSyncRevision) -> Adaptor:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        drivers = {
            name: TmshDriver(Connection.shell_over_rest(Connection.exchange(Peer(name, other)))) for name in ("a", "b")
        }
        return Adaptor.open(drivers, Providers.journal(folder.name))

    def test_a_group_has_the_commit_of_each_device(self) -> None:
        group = self.pair(OLD).device("b").config_sync_group(GROUP)
        self.assertEqual((group.local, group.kind, group.auto_sync), ("/Common/b", "sync-failover", False))
        self.assertEqual(group.members, {"/Common/a": NEW, "/Common/b": OLD})
        with self.assertRaises(TypeError):
            group.members["/Common/c"] = OLD  # type: ignore[index]

    def test_a_preview_tells_what_stops_a_push(self) -> None:
        intent = ConfigSyncIntent(writer="a", previous=OLD, target=TARGET)
        preview = Estate(self.pair(OLD)).preview_config_sync(intent)
        self.assertTrue(preview.ready and preview.receiving_peers_can_save)
        self.assertEqual((preview.intent, dict(preview.blocked)), (intent, {}))

        other = replace(OLD, originator="/Common/b")
        preview = Estate(self.pair(other)).preview_config_sync(intent)
        self.assertFalse(preview.ready)
        self.assertEqual(preview.blocked["b"], "revision")

    def test_a_group_with_the_new_commit_needs_no_push(self) -> None:
        estate = Estate(self.pair(NEW))
        evidence = estate.audit_config_sync(TARGET)
        self.assertTrue(evidence.converged)
        self.assertEqual(evidence.peers["b"].members["/Common/b"], NEW)

        intent = ConfigSyncIntent("a", OLD, TARGET)
        self.assertIsNone(estate.config_sync_status("run"))
        record = estate.apply_config_sync("run", intent)
        self.assertEqual((record.state, record.acknowledged), ("satisfied", False))
        self.assertEqual(record.evidence, evidence)
        self.assertEqual(estate.config_sync_status("run"), record)

    def test_an_input_must_be_a_class_of_the_module(self) -> None:
        with self.assertRaisesRegex(TypeError, "bigip_control.config_sync"):
            Estate(self.pair(NEW)).audit_config_sync(asdict(NEW))  # type: ignore[arg-type]

    def test_a_stage_gives_its_reservation(self) -> None:
        # The library leaves the absent parts out of a stored reservation.
        stored = {"before": TARGET._wire(), "expected": None, "evidence": None}
        reservation = ConfigSyncReservation._read(stored)
        self.assertEqual(reservation, ConfigSyncReservation(TARGET, None, None, None, None))


if __name__ == "__main__":
    unittest.main()
