# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The names that the layered API replaced stay out of the bindings, and one projection stays.

docs/design/layers.md, `What goes away`, and docs/plan.md, `Retire the old API`, have the names.
"""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
BINDINGS = ROOT / "bindings"
SUFFIXES = {".c", ".cpp", ".go", ".h", ".hpp", ".java", ".js", ".kt", ".mjs", ".mts", ".py", ".pyi", ".rb", ".rbs",
            ".swift", ".tcl", ".ts"}
LANGUAGES = {"c", "cpp", "go", "java", "js", "kotlin", "python", "ruby", "swift", "tcl"}
RETIRED = {
    "sessions and clients": """
        ReadSession ReadDriver CustomRestDriver RestClient RESTClient ArchiveView createClient IControlRest
        openSsh openRest openTmshOverRest RESTOver NewRoute InspectREST NewTmshWriter PreviewEstateWithDrivers""",
    "managed objects": """
        ManagedObject ManagedPool ManagedVirtual ManagedMonitor LtmReader ObjectKind MonitorKind PoolKind RuleKind
        VirtualKind DNSPoolKind WideIPKind managed_observe managedObserve""",
    "writers and plans": """
        FixtureRollout CheckedChange apply_declared applyDeclared ApplyDeclared writeSecret WriteSecret retire_secret
        retireSecret RetireSecret preview_readers previewReaders PreviewReaders legacy_code""",
}
# A second name for the same thing, in the way that each language marks one. Kotlin has no
# property without a getter, so a property that only takes a value marks its getter.
ALIAS = re.compile(r"^\s*(//|#|\*)+ Deprecated: |@deprecated\b|@Deprecated\b(?!\(WRITE_ONLY,)|\[\[deprecated|DeprecationWarning"
                   r"|@available\([^)]*deprecated", re.MULTILINE)


def sources():
    """The code of each binding that a program can call, without the tests, the examples and the pages."""
    for path in sorted(BINDINGS.rglob("*")):
        parts = path.relative_to(BINDINGS).parts
        if (parts[0] in LANGUAGES and path.suffix in SUFFIXES and path.is_file() and "_test." not in path.name
                and not {"test", "tests", "Tests", "examples", "Examples", "dist", "docs", "node_modules", ".build",
                         "target"}.intersection(parts)):
            yield path


def found(pattern, paths):
    return [f"{path.relative_to(ROOT)}: {match.group().strip()}"
            for path in paths for match in pattern.finditer(path.read_text(encoding="utf-8"))]


class RetiredNamesTest(unittest.TestCase):
    def test_each_binding_has_only_the_new_names(self):
        paths = list(sources())
        self.assertEqual({path.relative_to(BINDINGS).parts[0] for path in paths}, LANGUAGES)
        for group, names in RETIRED.items():
            with self.subTest(group):
                self.assertEqual(found(re.compile(rf"\b({'|'.join(names.split())})\b"), paths), [])

    def test_no_binding_keeps_an_alias(self):
        # F5 marks some properties of its documents as deprecated, and the generated types show that.
        own = [path for path in sources() if not path.is_relative_to(BINDINGS / "js/document")]
        self.assertEqual(found(ALIAS, own), [])

    def test_one_function_makes_a_managed_projection(self):
        """REST, tmsh, the archive and the estate preview give their records to the same function."""
        made = re.compile(r"^(?!\s*//).*\bProjected::Present \{ *(?=\n)|^(?!\s*//).*\bfn observe_in\b", re.MULTILINE)
        rust = [path for folder in ("crates", "bindings") for path in sorted((ROOT / folder).rglob("*.rs"))
                if not {"tests", "examples", "target"}.intersection(path.relative_to(ROOT).parts)]
        self.assertEqual({hit.split(":")[0] for hit in found(made, rust)}, {"crates/adaptor/src/projection.rs"})


if __name__ == "__main__":
    unittest.main()
