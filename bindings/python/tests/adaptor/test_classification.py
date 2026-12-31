# SPDX-License-Identifier: MIT

import json
import unittest

from bigip_control import Adaptor, Connection, FieldState, ObjectClassification, RestDriver
from bigip_control.adaptor import ObjectClassification as AdaptorClassification
from bigip_control.driver.rest import InventoryRequest, Response, inventory_snapshot
from bigip_control.transport import Exchange


KIND = "security/log/profile"
PATH = "/mgmt/tm/security/log/profile"


class LogProfiles(Exchange):
    def send(self, request):
        path = request.target.partition("?")[0]
        if request.method != "GET":
            raise ValueError(f"unexpected method: {request.method}")
        if path == "/mgmt/tm/sys/version":
            body = {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
            }}}}}
        elif path == "/mgmt/tm/cm/device":
            body = {"items": [{"selfDevice": True, "machineId": "fixture"}]}
        elif path == PATH:
            body = {"kind": "tm:security:log:profile:profilecollectionstate", "totalItems": 3, "items": [
                {"name": "system", "partition": "Common", "fullPath": "/Common/system",
                 "generation": 9_007_199_254_740_993, "builtIn": "enabled"},
                {"name": "unread", "partition": "Common", "fullPath": "/Common/unread"},
                {"name": "user", "partition": "Common", "fullPath": "/Common/user",
                 "generation": 14, "builtIn": "disabled"},
            ]}
        else:
            raise ValueError(f"unexpected route: {path}")
        return Response(200, (), json.dumps(body).encode())


class ClassificationTest(unittest.TestCase):
    def test_native_classification_on_full_and_identity_only_rows(self):
        driver = RestDriver(Connection.exchange(LogProfiles()))
        with Adaptor.open({"edge": driver}) as adaptor:
            view = adaptor.device("edge").load(KIND, whole=True)
            full = tuple(view.observation(key).classification for key in view.keys())
        del view

        capture = inventory_snapshot(driver, [InventoryRequest("edge", KIND, "Common", ("built-in",), 4, 4)])
        scan = capture.scan(KIND, partition="Common", fields=())
        del capture
        rows = scan.page(4).rows
        del scan, driver

        self.assertEqual(full, tuple(row.classification for row in rows))
        self.assertTrue(all(not row.fields for row in rows))
        by_name = {row.key.name: row for row in rows}
        system = by_name["/Common/system"].classification
        self.assertIs(AdaptorClassification, ObjectClassification)
        self.assertIsInstance(system, ObjectClassification)
        self.assertEqual((system.kind, system.field, system.source, system.revision),
                         ("system", "built-in", "rest", 9_007_199_254_740_993))
        user = by_name["/Common/user"].classification
        self.assertEqual((user.kind, user.field, user.source, user.revision),
                         ("user", "built-in", "rest", 14))
        unread = by_name["/Common/unread"].classification
        self.assertEqual((unread.kind, unread.field, unread.source, unread.revision), ("unknown", None, None, None))
        with self.assertRaises(AttributeError):
            system.kind = "user"

        local = by_name["/Common/system"]
        local.set("built-in", FieldState.default(False, "21.1.0.4"))
        self.assertEqual(local.classification.kind, "unknown")
        self.assertEqual(system.kind, "system")
