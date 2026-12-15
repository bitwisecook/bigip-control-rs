# SPDX-License-Identifier: MIT

"""Check that the wrapper coverage gate distinguishes gaps from unavailable drivers."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import wrapper_coverage as coverage

OPERATION = "rust:managed::ReadSession"
REST = "rest:GET /mgmt/tm/ltm/virtual"
OTHER_REST = "rest:GET /mgmt/tm/ltm/pool"
TMSH = "tmsh:modules/ltm/ltm_virtual.html"
INVENTORY = {
    OPERATION: {"family": "Rust API"},
    REST: {"family": "iControl REST"},
    OTHER_REST: {"family": "iControl REST"},
    TMSH: {"family": "tmsh"},
}
SOURCE = "scripts/dev/test_wrapper_coverage.py"
MANUAL = "api.html#availability"
PROOF = {
    "language": "wasm", "items": [OPERATION], "symbol": "ReadSession",
    "example": SOURCE, "test": SOURCE, "manual": MANUAL,
}
UNAVAILABLE = {
    "language": "wasm", "family": "iControl REST", "reason": "The browser has no direct REST carrier.",
    "test": SOURCE, "manual": MANUAL,
}


class CoverageTest(unittest.TestCase):
    def audit(self, unavailable, *, proof=PROOF, rendered_anchor=True):
        settings = {"languages": {"wasm": "browser"}, "unavailable": unavailable, "proof": [proof]}
        with tempfile.TemporaryDirectory() as work, patch.object(coverage, "inventory", return_value=INVENTORY):
            site = Path(work)
            (site / "api.html").write_text('<h2 id="availability">Availability</h2>' if rendered_anchor else "")
            return coverage.audit({"format_version": 1}, settings, site)

    def test_driver_family_is_documented_but_gaps_still_fail(self):
        report = self.audit([UNAVAILABLE])
        self.assertEqual(report["summary"]["wasm"]["iControl REST"],
                         {"covered": 0, "unavailable": 2, "unrecorded": 0})
        self.assertEqual(report["summary"]["wasm"]["tmsh"]["unrecorded"], 1)
        with patch.object(coverage, "load_inventory", return_value=report), patch(
            "sys.argv", ["wrapper_coverage.py", "rustdoc.json", "--require-complete"]
        ), redirect_stdout(StringIO()), self.assertRaises(SystemExit) as failure:
            coverage.main()
        self.assertEqual(failure.exception.code, 1)

    def test_completed_native_surface_accepts_documented_unavailability(self):
        report = self.audit([UNAVAILABLE, dict(UNAVAILABLE, family="tmsh", items=[TMSH])])
        self.assertEqual(report["unavailable"][1]["item_keys"], [TMSH])
        with patch.object(coverage, "load_inventory", return_value=report), patch(
            "sys.argv", ["wrapper_coverage.py", "rustdoc.json", "--require-complete"]
        ), redirect_stdout(StringIO()):
            coverage.main()

    def test_item_availability_can_coexist_with_native_sibling(self):
        report = self.audit([dict(UNAVAILABLE, items=[REST])], proof=dict(PROOF, items=[OPERATION, OTHER_REST]))
        self.assertEqual(report["summary"]["wasm"]["iControl REST"],
                         {"covered": 1, "unavailable": 1, "unrecorded": 0})

    def test_overlapping_availability_records_fail(self):
        with self.assertRaisesRegex(ValueError, "duplicate wasm unavailability"):
            self.audit([UNAVAILABLE, dict(UNAVAILABLE, items=[REST])])
        with self.assertRaisesRegex(ValueError, "unavailable driver overlaps wasm coverage"):
            self.audit([UNAVAILABLE], proof=dict(PROOF, items=[REST]))

    def test_availability_requires_a_driver_item_and_rendered_reference(self):
        with self.assertRaisesRegex(ValueError, "invalid unavailable items"):
            self.audit([dict(UNAVAILABLE, items=[OPERATION])])
        with self.assertRaisesRegex(ValueError, "invalid driver availability record"):
            self.audit([dict(UNAVAILABLE, family="Rust API", items=[OPERATION])])
        with self.assertRaisesRegex(ValueError, "missing rendered reference"):
            self.audit([UNAVAILABLE], rendered_anchor=False)
        with self.assertRaisesRegex(ValueError, "missing wasm availability test"):
            self.audit([dict(UNAVAILABLE, test="missing-fixture.py")])


if __name__ == "__main__":
    unittest.main()
