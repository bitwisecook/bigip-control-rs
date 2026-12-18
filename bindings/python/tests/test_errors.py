# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The error types: one per class, with the built-in base of the same meaning."""

import builtins
import errno
import json
import pathlib
import unittest
from typing import Any

from bigip_control import errors


def record(class_: str, code: str = "bigip.test", kind: str = "error", **more: Any) -> dict[str, Any]:
    fields: dict[str, Any] = {
        "kind": kind,
        "class": class_,
        "code": code,
        "message": "a test",
        "retry": {"advice": "never", "seconds": None},
        "delivery": "answered",
        "retryable": False,
        "operation": None,
        "target": None,
        "native": {"status": None, "message_id": None, "text": ""},
    }
    fields.update(more)
    return fields


class ErrorTest(unittest.TestCase):
    def test_each_class_has_its_type_and_built_in_base(self) -> None:
        cases = {
            "invalid": (errors.InvalidError, ValueError),
            "not-found": (errors.NotFoundError, LookupError),
            "missing-input": (errors.MissingInputError, LookupError),
            "denied": (errors.DeniedError, PermissionError),
            "unavailable": (errors.UnavailableError, ConnectionError),
            "internal": (errors.InternalError, RuntimeError),
            "stale": (errors.StaleError, errors.BigipError),
        }
        for class_, (kind, base) in cases.items():
            error = errors._make(record(class_))
            self.assertIsInstance(error, kind)
            self.assertIsInstance(error, base)
            self.assertEqual(error.class_, class_)

    def test_an_unknown_class_is_the_base_type_and_never_retryable(self) -> None:
        error = errors._make(record("from-the-future", retryable=True))
        self.assertIs(type(error), errors.BigipError)
        self.assertFalse(error.retryable())

    def test_in_doubt_extends_only_the_base(self) -> None:
        error = errors._make(
            record(
                "unavailable",
                kind="in-doubt",
                run="run-1",
                attempt="run-1.1",
                last_attempt={"class": "unavailable", "delivery": "maybe-delivered", "code": "x"},
            )
        )
        self.assertIsInstance(error, errors.InDoubtError)
        self.assertNotIsInstance(error, (ConnectionError, OSError, TimeoutError))
        assert isinstance(error, errors.InDoubtError)
        self.assertEqual((error.run.id, error.last_attempt.delivery), ("run-1", "maybe-delivered"))
        self.assertFalse(error.retryable())

    def test_a_lost_race_is_a_conflict_with_the_winner(self) -> None:
        error = errors._make(record("conflict", kind="lost-race", winner="run-2.1"))
        assert isinstance(error, errors.LostRaceError)
        self.assertIsInstance(error, errors.ConflictError)
        self.assertEqual(error.winner, "run-2.1")

    def test_except_star_matches_the_items_of_a_partial_error(self) -> None:
        refused = record("refused", code="bigip.refused")
        error = errors._make(record("refused", kind="partial", outcomes=[("east-a", None), ("east-b", refused)]))
        self.assertIsInstance(error, ExceptionGroup)
        matched: list[BaseException] = []
        try:
            raise error
        except* errors.RefusedError as group:
            matched.extend(group.exceptions)
            self.assertIsInstance(group, errors.PartialError)
        self.assertEqual([e.code for e in matched if isinstance(e, errors.BigipError)], ["bigip.refused"])


if __name__ == "__main__":
    unittest.main()


FIXTURES = pathlib.Path(__file__).resolve().parents[2] / "tests" / "errors.json"


class FixtureTest(unittest.TestCase):
    """The one table of error fixtures that every binding reads."""

    def test_each_fixture_has_its_type_fields_and_built_in_bases(self) -> None:
        table = json.loads(FIXTURES.read_text())
        for case in table["cases"]:
            with self.subTest(case["name"]):
                error = errors._make(case["record"])
                record = case["record"]
                self.assertEqual(type(error).__name__, case["type"])
                self.assertIsInstance(error, errors.BigipError)
                self.assertEqual(error.retryable(), case["retryable"])
                self.assertEqual(error.code, record["code"])
                self.assertEqual(error.class_, record["class"])
                self.assertEqual(error.retry, record["retry"]["advice"])
                self.assertEqual(error.delivery, record["delivery"])
                self.assertEqual(error.device, (record["device"] or {}).get("authority"))
                self.assertEqual(error.source, record["source"])
                self.assertEqual(len(error.attempts), len(record["attempts"]))
                for name in case["builtin"]["python"]:
                    self.assertIsInstance(error, getattr(builtins, name))
                for name in case["never"].get("python", ()):
                    self.assertNotIsInstance(error, getattr(builtins, name))
                if record["cause"]:
                    self.assertIsInstance(error.__cause__, errors.BigipError)
                    self.assertEqual(error.__cause__.code, record["cause"]["code"])

    def test_the_delay_and_the_errno_come_from_the_record(self) -> None:
        table = {c["name"]: c for c in json.loads(FIXTURES.read_text())["cases"]}
        exhausted = errors._make(table["exhausted"]["record"])
        self.assertEqual(exhausted.retry_after, 30.0)
        refused = errors._make(table["unavailable-not-sent"]["record"])
        self.assertEqual(refused.errno, errno.ECONNREFUSED)
        lost = errors._make(table["unavailable-lost"]["record"])
        self.assertEqual(lost.errno, errno.ECONNRESET)
