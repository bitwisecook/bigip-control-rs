# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The native Python device owns only verified original RRD bytes."""

import asyncio
import hashlib
import threading
import unittest
from dataclasses import replace

from bigip_control import Adaptor, AsyncAdaptor, BigipError, Connection
from bigip_control.driver.rest import RRDDataset
from bigip_control.profile import DeviceIdentity
from bigip_control.profile.rrd_archive import (
    RRDArchive, RRDArchiveOrigin, RRDArchiveReceipt, RRDArchiveRequest, RRDConsistency,
)
from bigip_control.transport import Exchange

DATA = b"RRD\0" b"0003\0" + bytes(range(20))
ORIGIN = RRDArchiveOrigin("east", DeviceIdentity("member1", "21.1.0", "0.0.4"), "boot-a")
REQUEST = RRDArchiveRequest(RRDDataset.CPU, len(DATA))
RECEIPT = RRDArchiveReceipt(
    ORIGIN, REQUEST.dataset, RRDConsistency.COORDINATED_READ, len(DATA), hashlib.sha256(DATA).hexdigest(),
)


class Unused(Exchange):
    def send(self, request):
        raise AssertionError("raw RRD must use only the explicit snapshot provider")


class Stream:
    def __init__(self, data=DATA, evidence=RECEIPT):
        self.data = data
        self.evidence = evidence
        self.offset = 0
        self.limits = []
        self.receipts = 0
        self.closed = 0

    def read(self, limit):
        self.limits.append(limit)
        data = self.data[self.offset:self.offset + min(7, limit)]
        self.offset += len(data)
        return data

    def receipt(self):
        self.receipts += 1
        return self.evidence

    def close(self):
        self.closed += 1


class Provider:
    def __init__(self, stream, last_origin=ORIGIN):
        self.stream = stream
        self.last_origin = last_origin
        self.origins = 0
        self.opens = []

    def origin(self):
        self.origins += 1
        return ORIGIN if self.origins == 1 else self.last_origin

    def open(self, expected, request):
        self.opens.append((expected, request))
        return self.stream


class ArchiveTest(unittest.TestCase):
    def setUp(self):
        self.adaptor = self.enterContext(Adaptor.open({"east": Connection.exchange(Unused())}))
        self.device = self.adaptor.device("east")

    def test_exact_owned_snapshot(self):
        stream = Stream()
        provider = Provider(stream)
        archive = self.device.rrd_archive(ORIGIN, REQUEST, provider)
        self.assertIsInstance(archive, RRDArchive)
        self.assertEqual(archive.data, DATA)
        self.assertEqual(archive.receipt, RECEIPT)
        self.assertIs(archive.receipt.dataset, RRDDataset.CPU)
        self.assertIs(archive.receipt.consistency, RRDConsistency.COORDINATED_READ)
        self.assertEqual(provider.origins, 2)
        self.assertEqual(provider.opens, [(ORIGIN, REQUEST)])
        self.assertEqual(stream.limits[-1], 1)
        self.assertEqual(stream.receipts, 1)
        self.assertEqual(stream.closed, 1)

    def test_wrong_authority_and_zero_ceiling_never_open(self):
        provider = Provider(Stream())
        with self.assertRaises(BigipError) as failure:
            self.device.rrd_archive(replace(ORIGIN, authority="west"), REQUEST, provider)
        self.assertEqual(failure.exception.code, "bigip.device.identity-changed")
        with self.assertRaises(ValueError):
            self.device.rrd_archive(ORIGIN, replace(REQUEST, max_bytes=0), provider)
        self.assertEqual(provider.origins, 0)
        self.assertEqual(provider.opens, [])

    def test_rejects_bad_evidence_and_closes(self):
        invalid_header = b"X" + DATA[1:]
        cases = [
            (Stream(DATA + b"extra"), ORIGIN, "bigip.rrd.archive-size"),
            (Stream(evidence=replace(RECEIPT, sha256="0" * 64)), ORIGIN, "bigip.rrd.archive-receipt"),
            (Stream(evidence=replace(RECEIPT, sha256="bad")), ORIGIN, "bigip.rrd.archive-receipt"),
            (Stream(evidence=replace(RECEIPT, consistency=RRDConsistency.UNVERIFIED)),
             ORIGIN, "bigip.rrd.archive-receipt"),
            (Stream(invalid_header, replace(RECEIPT, sha256=hashlib.sha256(invalid_header).hexdigest())),
             ORIGIN, "bigip.rrd.archive-receipt"),
            (Stream(), replace(ORIGIN, boot_id="boot-b"), "bigip.device.identity-changed"),
        ]
        for stream, last, code in cases:
            with self.subTest(code=code):
                provider = Provider(stream, last)
                with self.assertRaises(BigipError) as failure:
                    self.device.rrd_archive(ORIGIN, REQUEST, provider)
                self.assertEqual(failure.exception.code, code)
                self.assertEqual(stream.closed, 1)

    def test_throwing_callbacks_fail_without_exposing_provider_details(self):
        class Broken(Stream):
            def read(self, limit):
                raise OSError("private provider details")

        class BrokenClose(Stream):
            def close(self):
                super().close()
                raise OSError("private provider details")

        for stream in (Broken(), BrokenClose()):
            with self.subTest(stream=type(stream).__name__):
                with self.assertRaises(BigipError) as failure:
                    self.device.rrd_archive(ORIGIN, REQUEST, Provider(stream))
                self.assertEqual(failure.exception.code, "bigip.rrd.archive-provider")
                self.assertNotIn("private provider details", str(failure.exception))
                self.assertEqual(stream.closed, 1)

    def test_sync_timeout_discards_late_bytes_and_closes(self):
        entered = threading.Event()
        release = threading.Event()
        closed = threading.Event()

        class SlowStream(Stream):
            def read(self, limit):
                entered.set()
                if not release.wait(5):
                    raise AssertionError("test did not release the reader")
                return super().read(limit)

            def close(self):
                super().close()
                closed.set()

        stream = SlowStream()
        try:
            with self.assertRaises(TimeoutError):
                self.device.rrd_archive(ORIGIN, REQUEST, Provider(stream), timeout=0.5)
            self.assertTrue(entered.is_set())
        finally:
            release.set()
        self.assertTrue(closed.wait(2))
        self.assertEqual(stream.closed, 1)
        self.assertEqual(stream.receipts, 0)
        self.assertEqual(len(stream.limits), 1)

    def test_sync_rejects_coroutine_provider(self):
        class AsyncProvider(Provider):
            async def origin(self):
                return super().origin()

        provider = AsyncProvider(Stream())
        with self.assertRaises(BigipError) as failure:
            self.device.rrd_archive(ORIGIN, REQUEST, provider)
        self.assertEqual(failure.exception.code, "bigip.call.async-in-sync")
        self.assertEqual(provider.origins, 0)
        self.assertEqual(provider.opens, [])

    def test_rejects_chunk_larger_than_requested_even_with_remaining_capacity(self):
        class Oversized(Stream):
            def read(self, limit):
                return b"x" * (limit + 1)

        stream = Oversized()
        request = replace(REQUEST, max_bytes=256 * 1024)
        with self.assertRaises(BigipError) as failure:
            self.device.rrd_archive(ORIGIN, request, Provider(stream))
        self.assertEqual(failure.exception.code, "bigip.rrd.archive-provider")
        self.assertEqual(stream.closed, 1)


class AsyncArchiveTest(unittest.IsolatedAsyncioTestCase):
    async def test_native_async_provider_and_inflight_cancellation(self):
        entered = asyncio.Event()
        release = asyncio.Event()
        closed = asyncio.Event()
        loop = asyncio.get_running_loop()

        class AsyncStream(Stream):
            async def read(self, limit):
                self_loop = asyncio.get_running_loop()
                if self_loop is not loop:
                    raise AssertionError("callback ran on the wrong event loop")
                entered.set()
                await release.wait()
                return super().read(limit)

            async def receipt(self):
                return super().receipt()

            async def close(self):
                super().close()
                closed.set()

        class AsyncProvider(Provider):
            async def origin(self):
                return super().origin()

            async def open(self, expected, request):
                return super().open(expected, request)

        async with AsyncAdaptor.open({"east": Connection.exchange(Unused())}) as adaptor:
            device = adaptor.device("east")
            stream = AsyncStream()
            future = device.rrd_archive(ORIGIN, REQUEST, AsyncProvider(stream))
            try:
                await asyncio.wait_for(entered.wait(), 2)
                self.assertTrue(future.cancel())
                with self.assertRaises(asyncio.CancelledError):
                    await future
                await asyncio.sleep(0)
            finally:
                release.set()
            await asyncio.wait_for(closed.wait(), 2)
            self.assertEqual(stream.closed, 1)
            self.assertEqual(len(stream.limits), 1)
            self.assertEqual(stream.receipts, 0)
            archive = await asyncio.wait_for(device.rrd_archive(ORIGIN, REQUEST, AsyncProvider(AsyncStream())), 2)
            self.assertEqual(archive.data, DATA)
            self.assertEqual(archive.receipt, RECEIPT)
