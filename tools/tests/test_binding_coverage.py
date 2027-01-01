# SPDX-License-Identifier: MIT

"""The coverage inventory must separate a gap from a driver that is not available."""

from contextlib import redirect_stdout
import hashlib
from io import StringIO
from pathlib import Path
import json
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

import binding_coverage as coverage  # noqa: E402


OPERATION = "rust:managed::ReadSession"
REST = "rest:GET /mgmt/tm/ltm/virtual"
OTHER_REST = "rest:GET /mgmt/tm/ltm/pool"
TMSH = "tmsh:modules/ltm/ltm_virtual.html"
INVENTORY = {
    OPERATION: {"family": "Rust API", "kind": "function"},
    REST: {"family": "iControl REST"},
    OTHER_REST: {"family": "iControl REST"},
    TMSH: {"family": "tmsh"},
}
SOURCE = "tools/tests/test_binding_coverage.py"
MANUAL = "api.html#availability"
PROOF = {
    "language": "wasm", "items": [OPERATION], "symbol": "ReadSession",
    "example": SOURCE, "test": SOURCE, "manual": MANUAL,
}
UNAVAILABLE = {
    "language": "wasm", "family": "iControl REST", "reason": "The browser has no direct REST carrier.",
    "test": SOURCE, "manual": MANUAL,
}


def package(name, items, imported=()):
    root = {"name": name, "crate_id": 0, "visibility": "public", "span": None,
            "inner": {"module": {"items": list(items)}}}
    return {
        "root": 0, "includes_private": False,
        "index": {"0": root, **{str(key): item for key, item in items.items()}},
        "paths": {
            "0": {"crate_id": 0, "path": [name]},
            **{str(key): {"crate_id": 0, "path": [name, item["name"]]}
               for key, item in items.items() if item["name"]},
            **{str(key): {"crate_id": 1, "path": path} for key, path in imported},
        },
    }


def item(name, kind, body):
    return {"name": name, "crate_id": 0, "visibility": "public", "span": None, "inner": {kind: body}}


class ReExportTest(unittest.TestCase):
    def test_a_re_export_lists_the_items_of_the_package_that_defines_them(self):
        facade = package("facade", {
            1: item(None, "use", {"is_glob": False, "id": 90, "name": "read", "source": "driver::read"}),
            2: item(None, "use", {"is_glob": False, "id": 91, "name": "http", "source": "http"}),
        }, [(90, ["driver", "read"]), (91, ["http"])])
        driver = package("driver", {
            1: item("read", "module", {"items": [2]}),
            2: item(None, "use", {"is_glob": False, "id": 80, "name": "Identity", "source": "model::Identity"}),
        }, [(80, ["model", "Identity"])])
        model = package("model", {
            1: item("Identity", "struct", {"kind": {"plain": {"fields": [2]}}, "impls": []}),
            2: item("member", "struct_field", {}),
        })
        packages = {"driver": driver, "model": model}
        self.assertEqual(
            {name: entry["kind"] for name, entry in coverage.public_api(facade, packages.get).items()},
            {"read": "module", "read::Identity": "struct", "read::Identity::member": "struct_field",
             "http": "external re-export"},
        )


    def test_a_glob_expands_public_items_and_keeps_explicit_shadowing(self):
        facade = package("facade", {
            1: item("adaptor", "module", {"items": [2, 3]}),
            2: item("Store", "trait", {"items": []}),
            3: item(None, "use", {"is_glob": True, "id": 90, "name": "driver", "source": "driver"}),
        }, [(90, ["driver"])])
        driver = package("driver", {
            1: item("Store", "struct", {"kind": {"plain": {"fields": [2]}}, "impls": []}),
            2: item("member", "struct_field", {}),
            3: item("open", "function", {}),
            4: dict(item("private", "function", {}), visibility="crate"),
        })
        facade["index"]["0"]["inner"]["module"]["items"] = [1]
        driver["index"]["0"]["inner"]["module"]["items"] = [1, 3, 4]
        self.assertEqual(
            {name: entry["kind"] for name, entry in coverage.public_api(facade, {"driver": driver}.get).items()},
            {"adaptor": "module", "adaptor::Store": "trait", "adaptor::open": "function"},
        )
        with self.assertRaisesRegex(ValueError, "cannot resolve glob re-export.*driver"):
            coverage.public_api(facade)

    def test_a_local_glob_flattens_the_target_module(self):
        facade = package("facade", {
            1: item("driver", "module", {"items": [2]}),
            2: item("open", "function", {}),
            3: item(None, "use", {"is_glob": True, "id": 1, "name": "driver", "source": "self::driver"}),
        })
        facade["index"]["0"]["inner"]["module"]["items"] = [1, 3]
        self.assertEqual(
            {name: entry["kind"] for name, entry in coverage.public_api(facade).items()},
            {"driver": "module", "driver::open": "function", "open": "function"},
        )


    def test_operations_come_from_the_public_dispatch(self):
        source = """
fn invoke_with_drivers(operation: &str) {
    match operation {
        "connected_only" => (),
        _ => (),
    }
}
pub fn invoke_value(operation: &str) {
    match operation {
        "monitor_policy"
        | "endpoint_parse" => {
            match operation.len() {
                1 => (),
                _ => (),
            }
        },
        "rest_bind" => (),
        _ => (),
    }
}
"""
        with tempfile.TemporaryDirectory() as work:
            protocol = Path(work) / "protocol.rs"
            protocol.write_text(source)
            with patch.object(coverage, "PROTOCOL", (protocol,)):
                self.assertEqual(coverage.operations(), {
                    "connected_only", "monitor_policy", "endpoint_parse", "rest_bind",
                })


class RustOperationInventoryTest(unittest.TestCase):
    def test_namespace_rules_preserve_unmatched_aliases_and_unclassified_paths(self):
        symbols = (
            "transport::HttpExchange::exchange", "application::as3::parse",
            "blocking::ListDriver::new", "blocking::Device::diagnostic",
            "blocking::Device::onboarding_preview", "diagnostic",
            "blocking::Device::impl External::check",
        )
        items = {f"rust:{name}": {"family": "Rust API", "kind": "function"} for name in symbols}
        items.update({
            "rust:transport::HttpExchange": {"family": "Rust API", "kind": "trait"},
            "rust:other": {"family": "Rust API", "kind": "external re-export"},
            "operation:diagnostic": {"family": "Binding protocol"},
            REST: {"family": "iControl REST"},
        })
        report = coverage.rust_operation_inventory(items, {
            "onboarding.preview": {
                "rust": "rust:blocking::Device::onboarding_preview", "layer": "Onboarding",
            },
            "archive.open": {"rust": "rust:driver::archive::open", "layer": "Driver"},
        })
        self.assertEqual((report["total"], report["matched"], report["unmatched"]), (6, 1, 5))
        self.assertEqual(report["unresolved_reexports"], ["rust:other"])
        self.assertEqual(report["excluded_trait_implementation_methods"], 1)
        layers = report["by_layer"]
        self.assertEqual(layers["Onboarding"]["matched"], 1)
        self.assertEqual(layers["Transport"]["namespaces"]["transport::HttpExchange"]["unmatched"],
                         ["rust:transport::HttpExchange::exchange"])
        self.assertEqual(layers["Workload engine"]["namespaces"]["application::as3"]["unmatched"],
                         ["rust:application::as3::parse"])
        self.assertEqual(layers["Driver"]["namespaces"]["blocking::ListDriver"]["unmatched"],
                         ["rust:blocking::ListDriver::new"])
        self.assertEqual(layers["Unclassified"]["unmatched"], 2)
        self.assertEqual(layers["Unclassified"]["namespaces"]["(root)"]["unmatched"], ["rust:diagnostic"])
        self.assertEqual(layers["Unclassified"]["namespaces"]["blocking::Device"]["unmatched"],
                         ["rust:blocking::Device::diagnostic"])

    def test_companion_exports_count_in_the_same_reviewed_layer(self):
        primary, companion = "rust:blocking::Device::load", "rust:Device::load"
        items = {name: {"family": "Rust API", "kind": "function"} for name in (primary, companion)}
        report = coverage.rust_operation_inventory(items, {
            "adaptor.load": {"rust": primary, "rust_companions": [companion], "layer": "Adaptor"},
        })
        self.assertEqual((report["total"], report["matched"], report["unmatched"]), (2, 2, 0))
        self.assertEqual(report["by_layer"]["Adaptor"]["matched"], 2)

    def test_one_export_with_two_reviewed_layers_counts_once_and_stays_unclassified(self):
        item = "rust:application::plan"
        items = {item: {"family": "Rust API", "kind": "function"}}
        report = coverage.rust_operation_inventory(items, {
            "application.plan": {"rust": item, "layer": "Application"},
            "estate.plan": {"rust": item, "layer": "Estate"},
        })
        self.assertEqual(report["total"], 1)
        self.assertEqual(report["matched"], 1)
        self.assertEqual(set(report["by_layer"]), {"Unclassified"})
        self.assertEqual(report["by_layer"]["Unclassified"]["namespaces"]["application"]["unmatched"], [])

    def test_rustdoc_trait_members_participate_but_native_and_installed_proof_stay_open(self):
        rustdoc = package("bigip_control", {
            1: item("transport", "module", {"items": [2]}),
            2: item("Carrier", "trait", {"items": [3]}),
            3: item("exchange", "function", {}),
        })
        rustdoc["index"]["0"]["inner"]["module"]["items"] = [1]
        rustdoc["format_version"] = 1
        settings = {"languages": {"swift": "Swift"}, "archive_projections": {}}
        with patch.object(coverage, "operations", return_value=set()), patch.object(
            coverage, "rest_inventory", return_value={}
        ), patch.object(coverage, "tmsh_topics", return_value=()):
            report = coverage.audit(rustdoc, settings)
        self.assertEqual(report["covered"], {"swift": {}})
        self.assertEqual(report["summary"]["swift"]["Rust API"]["unrecorded"], 3)
        denominator = report["parity"]["rust_operations"]
        self.assertEqual((denominator["total"], denominator["matched"], denominator["unmatched"]), (1, 0, 1))
        self.assertEqual(
            denominator["by_layer"]["Transport"]["namespaces"]["transport::Carrier"]["unmatched"],
            ["rust:transport::Carrier::exchange"],
        )


class ParityTest(unittest.TestCase):
    def contract(self, **fields):
        return {
            "id": "adaptor.load", "layer": "Adaptor", "rust": OPERATION,
            "scope": "Load a test configuration.", "owner": "Adaptor maintainers", **fields,
        }

    def test_source_links_do_not_credit_installed_connected_or_published_proof(self):
        binding = {"symbol": "Device.load", "source": SOURCE, "fixture": SOURCE, "manual": MANUAL}
        settings = {
            "languages": {"swift": "Swift", "kotlin": "Kotlin"},
            "parity_owners": {"kotlin": "Kotlin maintainers"},
            "parity_contract": [
                self.contract(bindings={"swift": binding}, open={"kotlin": "A native entry point is pending."}),
                self.contract(id="adaptor.other", rust="rust:managed::Other"),
            ],
        }
        with patch.object(coverage, "inventory", return_value=INVENTORY):
            report = coverage.audit({"format_version": 1}, settings)
        parity = report["parity"]
        load = parity["contracts"]["adaptor.load"]
        self.assertEqual(load["rust_inventory"], "listed")
        self.assertEqual(parity["contracts"]["adaptor.other"]["rust_inventory"], "not enumerated")
        self.assertEqual(load["bindings"]["swift"]["public_api"], "present")
        self.assertEqual(load["bindings"]["kotlin"]["public_api"], "open")
        self.assertEqual(load["bindings"]["kotlin"]["owner"], "Kotlin maintainers")
        self.assertEqual(load["bindings"]["kotlin"]["gap"], "A native entry point is pending.")
        self.assertEqual(parity["contracts"]["adaptor.other"]["bindings"]["kotlin"]["public_api"],
                         "unreviewed")
        self.assertEqual(parity["summary_by_layer"]["swift"]["Adaptor"], {
            "contracts": 2, "public_api": 1, "open_api": 0, "fixture_source": 1, "manual_source": 1,
            "installed": 0, "connected": 0, "published_docs": 0,
        })
        self.assertEqual(report["summary"]["swift"]["Rust API"]["unrecorded"], 1)

    def proof_inventory(self):
        binding = {"symbol": "Device.load", "source": SOURCE, "fixture": SOURCE, "manual": MANUAL}
        return coverage.parity_inventory(INVENTORY, {
            "languages": {"swift": "Swift", "kotlin": "Kotlin"},
            "parity_contract": [self.contract(bindings={"swift": binding})],
        }, None)

    def test_receipt_records_each_kind_and_counts_a_contract_once(self):
        revision = "a" * 64
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            artifact = folder / "local.log"
            artifact.write_bytes(b"reviewed fixture results")
            digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
            installed = {"contract": "adaptor.load", "language": "swift", "kind": "installed",
                         "subject": SOURCE, "scope": "macOS arm64", "artifact": "local.log", "sha256": digest}
            proof = [installed, {**installed, "scope": "Linux arm64"},
                     {**installed, "kind": "connected", "subject": "Device.load", "scope": "scoped read fixture"},
                     {**installed, "kind": "published_docs", "subject": MANUAL, "scope": "versioned manual"}]
            receipt = folder / "receipt.json"
            receipt.write_text(json.dumps({"version": 1, "revision": revision, "proof": proof}))
            report = self.proof_inventory()
            self.assertEqual(coverage.add_parity_evidence(report, [receipt], revision), 4)
        bindings = report["contracts"]["adaptor.load"]["bindings"]
        self.assertEqual(report["evidence_revision"], revision)
        self.assertEqual(len(bindings["swift"]["evidence"]), 4)
        self.assertEqual(bindings["swift"]["evidence"][0]["receipt"], "receipt.json")
        self.assertRegex(bindings["swift"]["evidence"][0]["receipt_sha256"], r"^[a-f0-9]{64}$")
        for kind in ("installed", "connected", "published_docs"):
            self.assertEqual(bindings["swift"][kind], "recorded")
            self.assertEqual(bindings["kotlin"][kind], "unrecorded")
            self.assertEqual(report["summary_by_layer"]["swift"]["Adaptor"][kind], 1)

    def test_receipts_refuse_stale_wrong_escaping_or_duplicate_proofs(self):
        revision = "a" * 64
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            folder = root / "proofs"
            folder.mkdir()
            artifact = folder / "local.log"
            artifact.write_bytes(b"reviewed fixture results")
            (root / "outside.log").write_bytes(artifact.read_bytes())
            digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
            installed = {"contract": "adaptor.load", "language": "swift", "kind": "installed",
                         "subject": SOURCE, "scope": "macOS arm64", "artifact": "local.log", "sha256": digest}
            receipt = folder / "receipt.json"
            for version, proofs, message in (
                ("b" * 64, [installed], "source revision"),
                (revision, [installed, installed], "duplicate parity proof scope"),
                (revision, [installed, {**installed, "scope": "other", "sha256": "0" * 64}], "digest differs"),
                (revision, [{**installed, "artifact": "../outside.log"}], "beside its receipt"),
                (revision, [{**installed, "subject": "wrong fixture"}], "matching public API and subject"),
                (revision, [{**installed, "language": "kotlin"}], "matching public API and subject"),
            ):
                with self.subTest(message=message):
                    receipt.write_text(json.dumps({"version": 1, "revision": version, "proof": proofs}))
                    report = self.proof_inventory()
                    with self.assertRaisesRegex(ValueError, message):
                        coverage.add_parity_evidence(report, [receipt], revision)
                    self.assertNotIn("evidence_revision", report)
                    self.assertEqual(report["summary_by_layer"]["swift"]["Adaptor"]["installed"], 0)

    def test_unknown_language_and_duplicate_identifier_are_refused(self):
        settings = {"languages": {"swift": "Swift"}}
        with self.assertRaisesRegex(ValueError, "unknown language"):
            coverage.parity_inventory(INVENTORY, {
                **settings, "parity_contract": [self.contract(bindings={"typo": {}})],
            }, None)
        with self.assertRaisesRegex(ValueError, "duplicate parity contract"):
            coverage.parity_inventory(INVENTORY, {
                **settings, "parity_contract": [self.contract(), self.contract()],
            }, None)

    def test_source_and_rendered_manual_require_valid_targets(self):
        def settings(binding):
            return {
                "languages": {"kotlin": "Kotlin"},
                "parity_contract": [self.contract(bindings={"kotlin": binding})],
            }

        with self.assertRaisesRegex(ValueError, "missing kotlin parity entry point"):
            coverage.parity_inventory(INVENTORY, settings({
                "symbol": "Device.load", "source": "missing.kt",
            }), None)
        with self.assertRaisesRegex(ValueError, "invalid parity entry point fields"):
            coverage.parity_inventory(INVENTORY, settings({
                "symbol": "Device.load", "source": SOURCE, "installed": "passed",
            }), None)
        with self.assertRaisesRegex(ValueError, "must name a rendered HTML reference"):
            coverage.parity_inventory(INVENTORY, settings({
                "symbol": "Device.load", "source": SOURCE, "manual": "api.md#load",
            }), None)
        with tempfile.TemporaryDirectory() as work:
            site = Path(work)
            (site / "api.html").write_text("<p>Missing anchor</p>")
            with self.assertRaisesRegex(ValueError, "missing rendered reference"):
                coverage.parity_inventory(INVENTORY, settings({
                    "symbol": "Device.load", "source": SOURCE, "manual": MANUAL,
                }), site)


    def test_https_pending_language_preserves_existing_required_runtimes(self):
        settings = {
            "languages": {"python": "Python", "swift": "Swift"},
            "rest_https_runtimes": {"python": ["python"]},
            "rest_https_pending": {"swift": "Native loopback report pending."},
        }
        items = {REST: {"family": "iControl REST", "driver": "inspection"}}
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "python.json"
            path.write_text(json.dumps([REST]))
            reports, matrix = coverage.check_rest_https_reports([path], items, settings)
            printed = StringIO()
            with redirect_stdout(printed):
                self.assertEqual(coverage.report_rest_https(reports, matrix,
                                                           settings["rest_https_pending"]), [])
            self.assertIn("swift: REST HTTPS matrix qualification open", printed.getvalue())
            _, matrix = coverage.check_rest_https_reports([], items, settings)
            self.assertFalse(matrix["python"]["verified"])
        with self.assertRaisesRegex(ValueError, "invalid pending REST HTTPS language"):
            coverage.check_rest_https_reports([], items, {
                **settings, "rest_https_pending": {"python": "Already required."},
            })


class CoverageTest(unittest.TestCase):
    def audit(self, unavailable, *, proof=PROOF, rendered_anchor=True):
        settings = {"languages": {"wasm": "browser"}, "unavailable": unavailable, "proof": [proof]}
        with tempfile.TemporaryDirectory() as work, patch.object(coverage, "inventory", return_value=INVENTORY):
            site = Path(work)
            (site / "api.html").write_text('<h2 id="availability">Availability</h2>' if rendered_anchor else "")
            return {
                **coverage.audit({"format_version": 1}, settings, site),
                "rest_https_transport": {}, "rest_https_matrix": {},
            }

    def test_archive_proof_requires_its_field_page(self):
        item = "archive:ucs:pool.members"
        manual = "reference/wasm/archive/ucs/pool/members.html"
        settings = {"languages": {"wasm": "browser"}, "proof": [dict(PROOF, items=[item])]}
        with tempfile.TemporaryDirectory() as work, patch.object(
            coverage, "inventory", return_value={item: {"family": "Archive"}}
        ):
            site = Path(work)
            (site / "api.html").write_text('<h2 id="availability">Availability</h2>')
            with self.assertRaisesRegex(ValueError, "archive/ucs/pool/members.html"):
                coverage.audit({"format_version": 1}, settings, site)
            page = site / manual
            page.parent.mkdir(parents=True)
            page.write_text('<h3 id="wasm">JavaScript</h3>')
            report = coverage.audit({"format_version": 1}, settings, site)
            self.assertEqual(report["covered"]["wasm"][item]["manual"], f"{manual}#wasm")

    def test_driver_family_is_documented_but_gaps_still_fail(self):
        report = self.audit([UNAVAILABLE])
        self.assertEqual(report["summary"]["wasm"]["iControl REST"],
                         {"covered": 0, "unavailable": 2, "unrecorded": 0})
        self.assertEqual(report["summary"]["wasm"]["tmsh"]["unrecorded"], 1)
        with patch.object(coverage, "load_inventory", return_value=report), patch(
            "sys.argv", ["binding_coverage.py", "rustdoc.json", "--require-complete"]
        ), redirect_stdout(StringIO()), self.assertRaises(SystemExit) as failure:
            coverage.main()
        self.assertEqual(failure.exception.code, 1)

    def test_completed_native_surface_accepts_documented_unavailability(self):
        report = self.audit([UNAVAILABLE, dict(UNAVAILABLE, family="tmsh", items=[TMSH])])
        self.assertEqual(report["unavailable"][1]["item_keys"], [TMSH])
        self.assertEqual(report["parity"]["rust_operations"]["unmatched"], 1)
        printed = StringIO()
        with patch.object(coverage, "load_inventory", return_value=report), patch(
            "sys.argv", ["binding_coverage.py", "rustdoc.json", "--require-complete"]
        ), redirect_stdout(printed):
            coverage.main()
        self.assertIn("0 matched to parity contracts, 1 unmatched", printed.getvalue())

    def test_item_availability_can_coexist_with_native_sibling(self):
        report = self.audit([dict(UNAVAILABLE, items=[REST])], proof=dict(PROOF, items=[OPERATION, OTHER_REST]))
        self.assertEqual(report["summary"]["wasm"]["iControl REST"],
                         {"covered": 1, "unavailable": 1, "unrecorded": 0})

    def test_other_items_can_be_unavailable_by_name_or_by_group(self):
        settings = {"languages": {"wasm": "browser"}, "proof_groups": {"sessions": [OPERATION]},
                    "unavailable": [dict(UNAVAILABLE, family="Rust API", group="sessions")]}
        with patch.object(coverage, "inventory", return_value=INVENTORY):
            report = coverage.audit({"format_version": 1}, settings)
        self.assertEqual(report["unavailable"][0]["item_keys"], [OPERATION])
        self.assertEqual(report["summary"]["wasm"]["Rust API"], {"covered": 0, "unavailable": 1, "unrecorded": 0})

    def test_overlapping_availability_records_fail(self):
        with self.assertRaisesRegex(ValueError, "duplicate wasm unavailability"):
            self.audit([UNAVAILABLE, dict(UNAVAILABLE, items=[REST])])
        with self.assertRaisesRegex(ValueError, "unavailable driver overlaps wasm coverage"):
            self.audit([UNAVAILABLE], proof=dict(PROOF, items=[REST]))

    def test_availability_requires_a_driver_item_and_rendered_reference(self):
        with self.assertRaisesRegex(ValueError, "invalid unavailable items"):
            self.audit([dict(UNAVAILABLE, items=[OPERATION])])
        with self.assertRaisesRegex(ValueError, "invalid driver availability record"):
            self.audit([dict(UNAVAILABLE, family="Rust API")])
        with self.assertRaisesRegex(ValueError, "missing rendered reference"):
            self.audit([UNAVAILABLE], rendered_anchor=False)
        with self.assertRaisesRegex(ValueError, "missing wasm availability test"):
            self.audit([dict(UNAVAILABLE, test="missing-fixture.py")])


class HttpsMatrixTest(unittest.TestCase):
    settings = {
        "languages": {"python": "Python 3.10+"},
        "rest_https_runtimes": {"python": ["python-3.10", "python-3.14"]},
    }
    items = {
        REST: {"family": "iControl REST", "driver": "inspection"},
        "rest:PATCH /mgmt/tm/ltm/virtual": {"family": "iControl REST", "driver": "catalogue only"},
    }

    def check_cli(self, names, expected_exit):
        with tempfile.TemporaryDirectory() as work:
            args = ["binding_coverage.py", "--require-rest-https-matrix"]
            for name in names:
                path = Path(work) / f"{name}.json"
                path.write_text(json.dumps([REST]))
                args.extend(["--rest-https-requests", str(path)])
            with patch.object(coverage, "rest_inventory", return_value=self.items), patch.object(
                coverage.tomllib, "loads", return_value=self.settings
            ), patch("sys.argv", args), redirect_stdout(StringIO()) as output:
                if expected_exit is None:
                    coverage.main()
                else:
                    with self.assertRaises(SystemExit) as failure:
                        coverage.main()
                    self.assertEqual(failure.exception.code, expected_exit)
                return output.getvalue()

    def test_supplemental_report_does_not_replace_missing_runtime(self):
        output = self.check_cli(["python-3.10", "python-3.12"], 1)
        self.assertIn("python-3.12 (supplemental)", output)
        self.assertIn("reports pending: python-3.14", output)

    def test_both_runtime_reports_complete_the_matrix(self):
        output = self.check_cli(["python-3.10", "python-3.14"], None)
        self.assertNotIn("reports pending", output)

    def test_missing_all_reports_is_incomplete(self):
        output = self.check_cli([], 1)
        self.assertIn("reports pending: python-3.10, python-3.14", output)

    def test_required_matrix_cannot_silently_drop_a_native_language(self):
        settings = dict(self.settings, languages={"python": "Python 3.10+", "go": "Go 1.22+"})
        with self.assertRaisesRegex(ValueError, "missing native languages: go"):
            coverage.check_rest_https_reports([], self.items, settings)

    def test_invalid_request_report_cannot_verify_a_runtime(self):
        with tempfile.TemporaryDirectory() as work:
            report = Path(work) / "python-3.10.json"
            report.write_text(json.dumps([REST, REST]))
            with self.assertRaisesRegex(ValueError, "duplicates 1"):
                coverage.check_rest_https_reports([report], self.items, self.settings)

    def test_repeat_report_for_the_same_runtime_is_rejected(self):
        with tempfile.TemporaryDirectory() as work:
            report = Path(work) / "python-3.10.json"
            report.write_text(json.dumps([REST]))
            with self.assertRaisesRegex(ValueError, "duplicate HTTPS request report"):
                coverage.check_rest_https_reports([report, report], self.items, self.settings)


if __name__ == "__main__":
    unittest.main()
