# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The installed SDK resolves workload associations without making writes."""

import asyncio
import os
import threading
import unittest
from contextlib import AsyncExitStack
from unittest.mock import patch

from bigip_control import Adaptor, AsyncAdaptor, AsyncEstate, Connection, Estate, InvalidError, UnsupportedError, pool
from bigip_control.application.association import (
    AssociationObject,
    AssociationReport,
    AssociationSource,
    WorkloadAssociation,
    WorkloadId,
)
from bigip_control.transport import Exchange

POOL = pool("/Common/checkout")
MEMBER = POOL.part("ltm/pool/members", "/Common/web:443")
EAST = AssociationObject("east", MEMBER)
WEST = AssociationObject("west", MEMBER)
CHECKOUT = WorkloadId("registry", "checkout")
BILLING = WorkloadId("registry", "billing")


class Unused(Exchange):
    def __init__(self):
        self.requests = 0

    def send(self, request):
        self.requests += 1
        raise AssertionError("this resolver does not use a device transport")


def resolve(lookup):
    if lookup == CHECKOUT:
        rows = (WorkloadAssociation(CHECKOUT, EAST),
                WorkloadAssociation(CHECKOUT, WEST, "same name in two sites"))
    elif lookup == WEST:
        rows = (WorkloadAssociation(CHECKOUT, WEST), WorkloadAssociation(BILLING, WEST))
    else:
        raise AssertionError("unexpected association selector")
    return (AssociationSource("registry", "rev-2", rows),
            AssociationSource("labels", None, partial_reason="inventory unavailable"))


class AssociationTest(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.dict(os.environ, {"PATH": ""}))
        self.exchange = Unused()
        self.adaptor = self.enterContext(Adaptor.open({
            name: Connection.exchange(self.exchange) for name in ("east", "west")
        }))
        self.estate = Estate(self.adaptor)

    def test_both_directions_keep_source_and_parent(self):
        report = self.estate.workload_associations(CHECKOUT, resolve)
        self.assertIsInstance(report, AssociationReport)
        self.assertEqual(report.lookup, CHECKOUT)
        self.assertEqual(report.sources, resolve(CHECKOUT))
        reverse = self.estate.workload_associations(WEST, resolve)
        self.assertEqual(reverse.lookup, WEST)
        self.assertEqual(reverse.lookup.key.parent, POOL)
        self.assertEqual(reverse.sources, resolve(WEST))
        self.assertEqual(self.adaptor.device("east").claims([POOL]), [None])
        self.assertEqual(self.exchange.requests, 0)

    def test_bad_evidence_and_resolver_cause(self):
        other = pool("/Common/other").part("ltm/pool/members", "/Common/web:443")

        def wrong_parent(_lookup):
            return (AssociationSource("registry", "rev-2", (
                WorkloadAssociation(CHECKOUT, AssociationObject("west", other)),
            )),)

        with self.assertRaises(InvalidError) as failure:
            self.estate.workload_associations(WEST, wrong_parent)
        self.assertEqual(failure.exception.code, "bigip.observation.invalid")
        self.assertIsNone(failure.exception.__cause__)

        cause = OSError("the registry is unavailable")

        def broken(_lookup):
            raise cause

        with self.assertRaises(InvalidError) as failure:
            self.estate.workload_associations(CHECKOUT, broken)
        self.assertEqual(failure.exception.code, "bigip.observation.invalid")
        self.assertIs(failure.exception.__cause__, cause)
        self.assertEqual(self.exchange.requests, 0)

    def test_sync_refuses_coroutine_before_resolver_runs(self):
        called = []

        async def observer(lookup):
            called.append(lookup)
            return resolve(lookup)

        with self.assertRaises(UnsupportedError) as failure:
            self.estate.workload_associations(CHECKOUT, observer)
        self.assertEqual(failure.exception.code, "bigip.call.async-in-sync")
        self.assertEqual(called, [])

    def test_sync_deadline_discards_late_evidence(self):
        entered, release, completed = (threading.Event() for _ in range(3))

        def slow(lookup):
            entered.set()
            try:
                if not release.wait(5):
                    raise AssertionError("the fixture did not release its resolver")
                return resolve(lookup)
            finally:
                completed.set()

        try:
            with self.assertRaises(TimeoutError):
                self.estate.workload_associations(CHECKOUT, slow, timeout=0.2)
            self.assertTrue(entered.is_set())
            self.assertFalse(completed.is_set())
        finally:
            release.set()
        self.assertTrue(completed.wait(2))
        self.assertEqual(self.estate.workload_associations(CHECKOUT, resolve).sources, resolve(CHECKOUT))


class AsyncAssociationTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.enterContext(patch.dict(os.environ, {"PATH": ""}))
        self.exchange = Unused()
        stack = AsyncExitStack()
        self.addAsyncCleanup(stack.aclose)
        self.adaptor = await stack.enter_async_context(AsyncAdaptor.open({
            name: Connection.exchange(self.exchange) for name in ("east", "west")
        }))
        self.estate = AsyncEstate(self.adaptor)

    async def test_native_lookups_use_the_correct_callback_context(self):
        loop = asyncio.get_running_loop()
        caller = threading.get_ident()

        async def on_loop(lookup):
            self.assertIs(asyncio.get_running_loop(), loop)
            return resolve(lookup)

        def off_loop(lookup):
            self.assertNotEqual(threading.get_ident(), caller)
            return resolve(lookup)

        forward = await self.estate.workload_associations(CHECKOUT, on_loop)
        reverse = await self.estate.workload_associations(WEST, off_loop)
        self.assertEqual(forward.sources, resolve(CHECKOUT))
        self.assertEqual(reverse.lookup, WEST)
        self.assertEqual(reverse.sources, resolve(WEST))
        self.assertEqual(self.exchange.requests, 0)

    async def test_async_timeout_exception_is_retained_as_cause(self):
        cause = TimeoutError("registry timeout")

        async def broken(_lookup):
            raise cause

        with self.assertRaises(InvalidError) as failure:
            await asyncio.wait_for(self.estate.workload_associations(CHECKOUT, broken), 2)
        self.assertIs(failure.exception.__cause__, cause)

    async def test_cancellation_releases_the_resolver(self):
        entered, cancelled = asyncio.Event(), asyncio.Event()

        async def slow(_lookup):
            entered.set()
            try:
                await asyncio.Future()
            finally:
                cancelled.set()

        pending = self.estate.workload_associations(CHECKOUT, slow)
        await asyncio.wait_for(entered.wait(), 2)
        pending.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await pending
        await asyncio.wait_for(cancelled.wait(), 2)
        report = await self.estate.workload_associations(CHECKOUT, resolve)
        self.assertEqual(report.sources, resolve(CHECKOUT))
        self.assertEqual(self.exchange.requests, 0)
