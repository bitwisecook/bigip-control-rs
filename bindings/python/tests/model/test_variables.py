# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The value of a database variable in its own type."""

import unittest
from pathlib import Path
from typing import Literal

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.errors import BigipError, UnsupportedError
from bigip_control.model import sys
from bigip_control.model._kinds import OutsideRange, VariableRange
from bigip_control.model.addresses import parse_address

ARCHIVE = Path(__file__).parents[4] / "fixtures" / "variables" / "backup.ucs"


def variables(connection: Connection, format: Literal["scf", "ucs"]) -> dict[str, sys.Db]:
    device = Adaptor.open({"saved": ArchiveDriver(connection, format=format)}).device("saved")
    return dict(device.load(sys.Db).all(sys.Db))


class VariableTest(unittest.TestCase):
    found: dict[str, sys.Db]

    @classmethod
    def setUpClass(cls) -> None:
        cls.found = variables(Connection.file(ARCHIVE), "ucs")

    def test_each_value_and_default_has_its_own_type(self) -> None:
        self.assertEqual(self.found["lab.switch"].value, "enable")
        for name, value, default in (
            ("lab.switch", True, False),
            ("lab.color", "green", "blue"),
            ("lab.count", OutsideRange("17"), -1),
            ("lab.large", 7, 2**64 - 1),
            ("lab.address", parse_address("192.0.2.1%2"), None),
        ):
            with self.subTest(name):
                variable = self.found[name]
                self.assertEqual(variable.typed_value, value)
                self.assertIs(type(variable.typed_value), type(value))
                self.assertEqual(variable.typed_default, default)
                self.assertIs(type(variable.typed_default), type(default))

    def test_the_device_gives_the_range(self) -> None:
        self.assertEqual(
            self.found["lab.color"].permits,
            VariableRange("words", ("blue", "green"), None, None, "one of blue, green"),
        )
        count = self.found["lab.count"].permits
        self.assertEqual((count.type, count.min, count.max), ("integer", -1, 16))
        self.assertIsNone(self.found["lab.large"].permits.max)
        self.assertEqual(self.found["lab.address"].permits.type, "address")

    def test_the_value_of_a_secret_is_an_error_without_the_value(self) -> None:
        secret = self.found["lab.password"]
        with self.assertRaises(BigipError) as raised:
            secret.typed_value
        self.assertNotIn("hunter2", str(raised.exception))
        self.assertEqual(secret.permits.type, "text")

    def test_an_scf_gives_no_range(self) -> None:
        text = b'#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value "enable"\n}\n'
        variable = variables(Connection.bytes("saved.scf", text), "scf")["lab.switch"]
        self.assertEqual(variable.value, "enable")
        for name in ("typed_value", "typed_default", "permits"):
            with self.subTest(name), self.assertRaises(UnsupportedError) as raised:
                getattr(variable, name)
            self.assertEqual(raised.exception.code, "bigip.view.not-provided")
