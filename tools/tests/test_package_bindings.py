# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Tests of the package builder."""

import contextlib
import importlib.util
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import tcl_binding  # noqa: E402

SPEC = importlib.util.spec_from_file_location("package_bindings", TOOLS / "package-bindings.py")
package_bindings = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(package_bindings)


class BuildEach(unittest.TestCase):
    def test_a_failure_keeps_the_other_packages_and_no_file_of_its_own(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stderr(io.StringIO()), \
                contextlib.redirect_stdout(io.StringIO()):
            package = Path(folder)

            def broken():
                (package / "tcl.tar.gz").touch()
                (package / "tcl").mkdir()
                raise RuntimeError("no json")

            builders = {"go": (package / "go.zip").touch, "tcl": broken, "wasm": (package / "wasm.tgz").touch}
            failed = package_bindings.build_each(builders, builders, package)
            self.assertEqual(failed, {"tcl": "no json"})
            self.assertEqual({path.name for path in package.iterdir()}, {"go.zip", "wasm.tgz"})


class TclShells(unittest.TestCase):
    def shells(self, found, tcllib, abi):
        with mock.patch.object(tcl_binding, "shells", return_value=found), \
                mock.patch.object(tcl_binding, "has_tcllib", side_effect=tcllib.__contains__):
            return tcl_binding.test_shells(abi)

    def test_another_interpreter_of_the_abi_can_test(self):
        found = [("a", "90"), ("b", "90"), ("c", "86")]
        self.assertEqual(self.shells(found, {"b"}, {"90"}), ([("b", "90")], []))

    def test_an_abi_that_no_interpreter_tests_is_named(self):
        found = [("a", "90"), ("c", "86")]
        self.assertEqual(self.shells(found, {"c"}, {"86", "90"}), ([("c", "86")], ["a"]))


if __name__ == "__main__":
    unittest.main()
