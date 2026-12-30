# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import json
import unittest
from dataclasses import FrozenInstanceError

from bigip_control import Adaptor, AsyncAdaptor, ArchiveDriver, Connection, RestDriver, transport
from bigip_control.tls import ExpiryState, certificate_expiry_inventory


_KIND = "sys/file/ssl-cert"
_ROUTE = "/mgmt/tm/sys/file/ssl-cert"


class CertificateExchange(transport.Exchange):
    def __init__(self, status, body):
        self.status = status
        self.body = json.dumps(body).encode()
        self.reads = 0

    def send(self, request):
        assert request.method == "GET" and not request.content
        assert request.target.split("?", 1)[0] == _ROUTE
        self.reads += 1
        return transport.Response(self.status, (), self.body)


def file(name, **fields):
    return {"name": name, "partition": "Common", "fullPath": f"/Common/{name}", **fields}


class CertificateExpiryTest(unittest.TestCase):
    def rest_inventory(self, status, payload):
        wire = CertificateExchange(status, payload)
        driver = RestDriver(Connection.exchange(wire))
        with Adaptor.open({"edge": driver}) as adaptor:
            view = adaptor.device("edge").load(_KIND, whole=True, partial=True)
            reads = wire.reads
            result = certificate_expiry_inventory(view)
            self.assertEqual(wire.reads, reads)
            self.assertGreater(reads, 0)
        return result

    def test_exact_time_and_independent_file_states(self):
        report = self.rest_inventory(200, {"items": [
            file("a.crt", expirationDate=-1),
            file("b.crt", expirationDate=2**31),
            file("c.crt", expirationDate="soon"),
            file("d.crt"),
        ]})
        self.assertEqual(report.authority, "edge")
        self.assertGreater(report.read_at_unix_ns, 0)
        self.assertTrue(report.complete)
        self.assertIsNone(report.refusal)
        rows = {row.key.name: row for row in report.files}
        self.assertEqual(rows["/Common/a.crt"].expires_unix_ns, -1_000_000_000)
        self.assertIsNone(rows["/Common/a.crt"].unavailable)
        self.assertEqual(rows["/Common/b.crt"].expires_unix_ns, 2**31 * 1_000_000_000)
        self.assertIs(rows["/Common/c.crt"].unavailable.state, ExpiryState.INVALID)
        self.assertIs(rows["/Common/d.crt"].unavailable.state, ExpiryState.MISSING)
        with self.assertRaises(FrozenInstanceError):
            report.complete = False

    def test_complete_empty_and_refused_are_distinct(self):
        empty = self.rest_inventory(200, {"items": []})
        self.assertEqual(empty.files, ())
        self.assertTrue(empty.complete)
        self.assertIsNone(empty.refusal)
        denied = self.rest_inventory(403, {"code": 403, "message": "Certificate list refused"})
        self.assertEqual(denied.files, ())
        self.assertFalse(denied.complete)
        self.assertEqual(denied.refusal.class_name, "denied")
        self.assertTrue(denied.refusal.code)

    def test_saved_file_has_unread_metadata(self):
        connection = Connection.bytes("saved.scf", b"sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n")
        with Adaptor.open({"saved": ArchiveDriver(connection, format="scf")}) as adaptor:
            report = certificate_expiry_inventory(adaptor.device("saved").load(_KIND))
        file_row, = report.files
        self.assertEqual(file_row.key.name, "/Common/saved.crt")
        self.assertIsNone(file_row.expires_unix_ns)
        self.assertIs(file_row.unavailable.state, ExpiryState.UNREAD)
        self.assertIsNotNone(file_row.unavailable.unread_reason)


class AsyncCertificateExpiryTest(unittest.IsolatedAsyncioTestCase):
    async def test_async_load_uses_the_same_projection(self):
        wire = CertificateExchange(200, {"items": [file("epoch.crt", expirationDate=0)]})
        async with AsyncAdaptor.open({"async-edge": RestDriver(Connection.exchange(wire))}) as adaptor:
            view = await adaptor.device("async-edge").load(_KIND, whole=True)
            count = wire.reads
            result = certificate_expiry_inventory(view)
            self.assertEqual(wire.reads, count)
        row, = result.files
        self.assertEqual(result.authority, "async-edge")
        self.assertEqual(row.key.name, "/Common/epoch.crt")
        self.assertEqual(row.expires_unix_ns, 0)
        self.assertIsNone(row.unavailable)
