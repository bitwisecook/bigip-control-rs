# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Archive options in the canonical adaptor."""

import asyncio
import json
import unittest
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, AsyncAdaptor, BigipError, Connection, Providers
from bigip_control.adaptor import Adaptor as ProjectionAdaptor, DriverError, ObjectId, ObservationState
from bigip_control.estate import Estate, preview_with_drivers
from bigip_control.secret import SecretToken

FIXTURES = Path(__file__).resolve().parents[5] / "bigip-archive-rs" / "fixtures"
POOL = "/Common/web_pool"


class ArchiveDriverTest(unittest.TestCase):
    def test_encrypted_ucs_resolves_the_passphrase_at_each_read(self):
        lookups = []

        def resolver(lookup):
            lookups.append(lookup.location)
            return (FIXTURES / "sample.passphrase").read_bytes()

        profiles = {
            "plain": ArchiveDriver(Connection.file(FIXTURES / "sample.ucs"), format="ucs"),
            "encrypted": ArchiveDriver(
                Connection.file(FIXTURES / "sample-encrypted.ucs"),
                format="ucs",
                passphrase=SecretToken("archive-passphrase"),
            ),
        }
        providers = Providers.in_memory().secrets(resolver)
        with Adaptor.open(profiles, providers=providers) as adaptor:
            self.assertEqual(lookups, [])
            plain = adaptor.device("plain")
            encrypted = adaptor.device("encrypted")
            plain_key = plain.key("ltm/pool", POOL)
            key = encrypted.key("ltm/pool", POOL)
            fields = plain.load(keys=[plain_key]).get(plain_key).fields
            self.assertEqual(lookups, [])
            for _ in range(2):
                observations = encrypted.load(keys=[key]).get(key)
                self.assertEqual(observations.presence, "present")
                self.assertEqual(
                    {name: state.value for name, state in observations.fields.items()},
                    {name: state.value for name, state in fields.items()},
                )
            self.assertEqual(lookups, ["archive-passphrase", "archive-passphrase"])

        async def open_async():
            async def async_resolver(lookup):
                return resolver(lookup)

            async_providers = Providers.in_memory().secrets(async_resolver)
            async with AsyncAdaptor.open(profiles, providers=async_providers) as adaptor:
                device = adaptor.device("encrypted")
                key = device.key("ltm/pool", POOL)
                view = await device.load(keys=[key])
                self.assertEqual(view.get(key).presence, "present")

        asyncio.run(open_async())
        self.assertEqual(lookups, ["archive-passphrase"] * 3)

    def test_encrypted_ucs_protected_projection_and_connected_estate(self):
        manifest_path = Path(__file__).resolve().parents[4] / "fixtures/estate/checkout-rehearsal.json"
        manifest = json.loads(manifest_path.read_text())["manifest"]
        encrypted = (FIXTURES / "sample-encrypted.ucs").read_bytes()
        driver = ArchiveDriver(
            Connection.bytes("snapshot", encrypted),
            passphrase=SecretToken("archive-passphrase"),
        )
        lookups = []

        def resolver(lookup):
            lookups.append(lookup.location)
            return (FIXTURES / "sample.passphrase").read_bytes()

        providers = Providers.in_memory().secrets(resolver)
        with self.assertWarns(DeprecationWarning):
            projection = ProjectionAdaptor(driver=driver, authority="east", providers=providers)
        observed = projection.observe(ObjectId("east", "ltm/pool", POOL), fields=["members"])
        self.assertEqual(observed.state, ObservationState.PRESENT)
        self.assertGreater(len(projection.load("ltm/pool")), 0)

        plain = ArchiveDriver(Connection.file(FIXTURES / "sample.ucs"))
        expected = preview_with_drivers(manifest, connections={"east": plain})
        connected = {"east": driver}
        self.assertEqual(
            preview_with_drivers(manifest, connections=connected, providers=providers), expected
        )
        planned = Estate(manifest, connected, providers=providers).preview()
        self.assertEqual(len(planned.steps), len(expected["steps"]))
        self.assertEqual(lookups, ["archive-passphrase"] * 4)

        def failed(_lookup):
            raise RuntimeError("private resolver message")

        providers = Providers.in_memory().secrets(failed)
        with self.assertWarns(DeprecationWarning), self.assertRaises(DriverError) as caught:
            ProjectionAdaptor(driver=driver, authority="east", providers=providers)
        self.assertNotIn("private resolver message", str(caught.exception))
        diagnostics = Estate(manifest, connected, providers=providers).preview().diagnostics
        east = [diagnostic for diagnostic in diagnostics if diagnostic.id.authority == "east"]
        self.assertTrue(east)
        self.assertTrue(all(d.code == "bigip.read.failed" for d in east))
        self.assertTrue(all("private resolver message" not in d.message for d in east))

    def test_explicit_qkview_refuses_an_encrypted_ucs_without_asking_for_a_secret(self):
        def resolver(lookup):
            raise AssertionError(f"unexpected lookup for {lookup.location}")

        driver = ArchiveDriver(
            Connection.file(FIXTURES / "sample-encrypted.ucs"),
            format="qkview",
            passphrase=SecretToken("archive-passphrase"),
        )
        with Adaptor.open({"archive": driver}, providers=Providers.in_memory().secrets(resolver)) as adaptor:
            with self.assertRaises(BigipError) as caught:
                adaptor.device("archive").load("ltm/pool")
            self.assertEqual(caught.exception.code, "bigip.archive.format")

    def test_passphrase_resolver_errors_are_redacted(self):
        def resolver(_lookup):
            raise RuntimeError("private resolver message")

        driver = ArchiveDriver(
            Connection.file(FIXTURES / "sample-encrypted.ucs"),
            passphrase=SecretToken("archive-passphrase"),
        )
        with Adaptor.open({"archive": driver}, providers=Providers.in_memory().secrets(resolver)) as adaptor:
            with self.assertRaises(BigipError) as caught:
                adaptor.device("archive").load("ltm/pool")
            self.assertEqual(caught.exception.code, "bigip.archive.decrypt")
            self.assertNotIn("private resolver message", str(caught.exception))
            self.assertIsNone(caught.exception.__cause__)
