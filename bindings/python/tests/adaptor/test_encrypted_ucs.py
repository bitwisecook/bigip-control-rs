# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Verify native archive staging through the installed Python adaptor."""

import asyncio
import hashlib
import io
import unittest

from bigip_control import Adaptor, AsyncAdaptor, BigipError, Connection, RestDriver
from bigip_control.adaptor import EncryptedUCSReceipt, EncryptedUCSRequest
from bigip_control.transport import Exchange, Response

DATA = b"\x8cverified archive body tail"
MEMBER = "machineId:edge"
VERSION = "21.1.0.4"
BUILD = "0.0.3"
DIGEST = hashlib.sha256(DATA).hexdigest()


def reviewed():
    return EncryptedUCSRequest(
        member=MEMBER, version=VERSION, build=BUILD, name="reviewed.ucs",
        size=len(DATA), sha256=DIGEST,
    )


class UCSExchange(Exchange):
    verifies_tls = True

    def __init__(self, *, changed=False):
        self.parts = 0
        self.changed = changed

    def drivers(self):
        return {"edge": RestDriver(Connection.exchange(self).with_account("ucs-reader"))}

    def send(self, request):
        assert request.method == "GET"
        if request.target == "/mgmt/tm/auth/user/ucs-reader":
            return Response(200, (), b'{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}')
        if request.target == "/mgmt/tm/sys/version":
            return Response(200, (), b'{"entries":{"version":{"nestedStats":{"entries":'
                            b'{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}')
        if request.target == "/mgmt/tm/cm/device":
            return Response(200, (), b'{"items":[{"selfDevice":true,"machineId":"edge"}]}')
        assert request.target == "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs"
        source_range = {name.lower(): value for name, value in request.headers}["content-range"]
        self.parts += 1
        if self.parts == 1:
            assert source_range == "0-26/0"
            return Response(200, (("Content-Range", "0-21/27"),), DATA[:22])
        assert self.parts == 2 and source_range == "22-26/0"
        return Response(200, (("Content-Range", "22-26/27"),), b" fail" if self.changed else DATA[22:])


class Staging(io.BytesIO):
    def __init__(self):
        super().__init__()
        self.flushes = 0

    def flush(self):
        self.flushes += 1
        return super().flush()


class EncryptedUCSTest(unittest.IsolatedAsyncioTestCase):
    def assert_receipt(self, receipt, staging):
        self.assertIsInstance(receipt, EncryptedUCSReceipt)
        self.assertEqual((receipt.member, receipt.version, receipt.build), (MEMBER, VERSION, BUILD))
        self.assertEqual((receipt.size, receipt.sha256), (len(DATA), DIGEST))
        self.assertEqual((staging.getvalue(), staging.flushes), (DATA, 1))

    def test_verified_sync_and_deadline(self):
        exchange = UCSExchange()
        with Adaptor.open(exchange.drivers()) as adaptor:
            device = adaptor.device("edge")
            staging = Staging()
            with self.assertRaises(BigipError):
                device.download_encrypted_ucs(reviewed(), staging, max_bytes=27, timeout=0)
            self.assertEqual((exchange.parts, staging.flushes), (0, 0))
            receipt = device.download_encrypted_ucs(reviewed(), staging, max_bytes=27, timeout=5)
            self.assert_receipt(receipt, staging)
            self.assertEqual(exchange.parts, 2)

    def test_digest_mismatch_and_original_writer_error(self):
        exchange = UCSExchange(changed=True)
        with Adaptor.open(exchange.drivers()) as adaptor:
            staging = Staging()
            with self.assertRaises(BigipError) as changed:
                adaptor.device("edge").download_encrypted_ucs(reviewed(), staging, max_bytes=27)
            self.assertEqual(changed.exception.code, "bigip.file.digest")
            self.assertEqual((exchange.parts, staging.flushes), (2, 0))

        denied = OSError("the staging writer refused the part")

        class Failing(Staging):
            def write(self, part):
                raise denied

        exchange = UCSExchange()
        with Adaptor.open(exchange.drivers()) as adaptor:
            staging = Failing()
            with self.assertRaises(OSError) as caught:
                adaptor.device("edge").download_encrypted_ucs(reviewed(), staging, max_bytes=27)
            self.assertIs(caught.exception, denied)
            self.assertEqual((exchange.parts, staging.flushes), (1, 0))

    async def test_verified_async(self):
        exchange = UCSExchange()
        async with AsyncAdaptor.open(exchange.drivers()) as adaptor:
            staging = Staging()
            receipt = await adaptor.device("edge").download_encrypted_ucs(reviewed(), staging, max_bytes=27)
            self.assert_receipt(receipt, staging)
        self.assertEqual(exchange.parts, 2)

    async def test_cancellation_joins_active_staging(self):
        started = asyncio.Event()
        release = asyncio.Event()
        finished = asyncio.Event()

        class Held(Staging):
            async def write(self, part):
                started.set()
                await release.wait()
                count = super().write(part)
                finished.set()
                return count

        exchange = UCSExchange()
        async with AsyncAdaptor.open(exchange.drivers()) as adaptor:
            staging = Held()
            pending = asyncio.create_task(
                adaptor.device("edge").download_encrypted_ucs(reviewed(), staging, max_bytes=27)
            )
            try:
                await asyncio.wait_for(started.wait(), 5)
                for _ in range(2):
                    pending.cancel()
                    await asyncio.sleep(0)
                    self.assertFalse(pending.done())
            finally:
                release.set()
            with self.assertRaises(asyncio.CancelledError):
                await asyncio.wait_for(pending, 5)
            self.assertTrue(finished.is_set())
            self.assertEqual((exchange.parts, staging.flushes), (1, 0))
