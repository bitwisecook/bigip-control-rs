# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The reads of Declarative Onboarding."""

import asyncio
from pathlib import Path
import unittest

from bigip_control import (
    Adaptor, AsyncAdaptor, Connection, InvalidError, NotFoundError, RestDriver,
)
from bigip_control.baseline import (
    OnboardingChanges, OnboardingEntry, OnboardingExtension, OnboardingObjectEffect, OnboardingPreview, OnboardingTask,
    OnboardingUnmapped,
)
from bigip_control.document import onboarding
from bigip_control.secret import SecretToken
from bigip_control.transport import Exchange, Request, Response

FOLDER = Path(__file__).resolve().parents[4] / "fixtures" / "onboarding"
DOCUMENT = (FOLDER / "document.json").read_text()
TASK = "d7b29a78-374f-4d15-ae25-90e23bfc312c"


class Replies(Exchange):
    def __init__(self) -> None:
        lines = (FOLDER / "replies.tsv").read_text().splitlines()
        self.replies = {(method, path): (int(status), body)
                        for method, path, status, body in (line.split("\t") for line in lines)}

    def send(self, request: Request) -> Response:
        status, body = self.replies[request.method, request.target.partition("?")[0]]
        return Response(status, (), body.encode())


class Missing(Exchange):
    def send(self, request: Request) -> Response:
        return Response(404, (), b"{}")


class OnboardingTest(unittest.TestCase):
    def check(
        self, extension: OnboardingExtension, preview: OnboardingPreview, changes: OnboardingChanges,
        task: OnboardingTask,
    ) -> None:
        self.assertEqual(extension, OnboardingExtension("1.49.0", "1.49.0", "1.0.0"))
        self.assertEqual(preview.requested[0], OnboardingEntry("VLAN", "internal", ("mtu", "tag")))
        self.assertEqual((preview.previous, preview.possible_restores), ((), ()))
        self.assertEqual(preview.observed, (OnboardingEntry("VLAN", "spare", ("tag",)),))
        match preview.side_effects:
            case (OnboardingObjectEffect(kind="remove", class_name="VLAN", name=name) as effect,):
                self.assertEqual(name, "spare")
                self.assertIn("/Common/spare", str(effect))
            case other:
                self.fail(f"{other}")
        [mtu] = [change for change in changes.fields if change.field == "mtu"]
        assert mtu.key and mtu.now and mtu.after
        self.assertEqual((mtu.key.kind, mtu.key.name), ("net/vlan", "/Common/internal"))
        self.assertEqual((mtu.effect, mtu.reason, mtu.now.value, mtu.after.value), ("change", None, 1500, 9000))
        self.assertIn(OnboardingUnmapped("License", "/Common/license/regKey"), changes.unmapped)
        self.assertNotIn("fixture-document-value", f"{preview} {changes}")
        self.assertEqual(task, OnboardingTask(TASK, "succeeded", 200, False, None))

    def test_the_reads_give_typed_reports(self) -> None:
        device = Adaptor.open({"edge": RestDriver(Connection.exchange(Replies()))}).device("edge")
        for document in (DOCUMENT, onboarding.parse(DOCUMENT)):
            self.check(device.onboarding_extension(timeout=10), device.onboarding_preview(document),
                       device.onboarding_changes(document), device.onboarding_task(TASK))
            token = SecretToken("document", version="v1")
            self.assertEqual(device.onboarding(document, token, "reviewed").request_id, "reviewed")

    def test_the_async_reads_give_the_same(self) -> None:
        async def run() -> None:
            adaptor = AsyncAdaptor.open({"edge": RestDriver(Connection.exchange(Replies()))})
            device = adaptor.device("edge")
            self.check(*await asyncio.gather(
                device.onboarding_extension(), device.onboarding_preview(DOCUMENT),
                device.onboarding_changes(DOCUMENT), device.onboarding_task(TASK)))

        asyncio.run(run())

    def test_errors_have_no_text_of_the_document(self) -> None:
        device = Adaptor.open({"edge": RestDriver(Connection.exchange(Missing()))}).device("edge")
        with self.assertRaises(NotFoundError):
            device.onboarding_extension()
        with self.assertRaises(InvalidError):
            device.onboarding_task("../info")
        for call in (device.onboarding_preview, device.onboarding_changes):
            with self.assertRaises(InvalidError) as raised:
                call('{"password": fixture-secret}')
            self.assertNotIn("fixture-secret", str(raised.exception))


if __name__ == "__main__":
    unittest.main()
