#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render the existing language manuals into a portable GitHub Pages site."""

import argparse
from collections import Counter
from functools import cache, partial
from html import escape
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib
import zipfile
from urllib.parse import quote, unquote, urlsplit, urlunsplit

from manual_examples import example_styles, highlighted_code
import html_rewrite
import manual_mermaid
import native_binding_docs
import python_catalogue_docs
import render_rest_usage
import binding_coverage
import binding_scenarios
import render_archive_reference
import render_tcl_reference

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
SITE = os.environ.get("BIGIP_DOCS_SITE", "https://bitwisecook.github.io/bigip-control-rs/")
PYTHON_SOURCE = ROOT / "bindings/python/docs/api"
PYTHON_MANUAL = "python-api"
TCL_SOURCE = ROOT / "bindings/tcl/bigip.man"
TCL_MANUAL = "tcl-api"
GO_SOURCE = ROOT / "bindings/go/doc.go"
GO_MANUAL = "go-api"
DESIGN_FOLDER = "docs/design"
MANUAL_FOLDERS = ("bindings", "crates/control/docs", "docs/guides", DESIGN_FOLDER,
                  "docs/lab-results", "docs/reviews")
DOC_IMAGES = {".avif", ".gif", ".jpeg", ".jpg", ".png", ".svg", ".webp"}
# The site has these generated folders but the repository does not. The pages link to them with repository paths.
SITE_FOLDERS = {"coverage", "reference", "rustdoc", "swift-api", "kotlin-api", PYTHON_MANUAL, TCL_MANUAL, GO_MANUAL,
                *(folder for folder, _ in native_binding_docs.NATIVE.values())}
NODE_GETTING_STARTED = "bindings/js/docs/getting-started.html"

MANUALS = {
    "rust": ("crates/control/docs/index.html", "crates/control/docs", "reference/rust", "rustdoc"),
    "python": ("bindings/python/docs/index.html", "bindings/python/docs", "reference/python", PYTHON_MANUAL),
    "go": ("bindings/go/docs/index.html", "bindings/go/docs", "reference/go", GO_MANUAL),
    "c": ("bindings/c/docs/index.html", "bindings/c/docs", "reference/c"),
    "cpp": ("bindings/cpp/docs/index.html", "bindings/cpp/docs", "reference/cpp"),
    "tcl": ("bindings/tcl/docs/index.html", "bindings/tcl/docs", "reference/tcl", TCL_MANUAL),
    "ruby": ("bindings/ruby/docs/index.html", "bindings/ruby/docs", "reference/ruby"),
    "java": ("bindings/java/docs/index.html", "bindings/java/docs", "reference/java"),
    "javascript": ("bindings/js/README.html", "bindings/js/docs/javascript", "reference/javascript", NODE_GETTING_STARTED),
    "typescript": ("bindings/js/typescript.html", "bindings/js/docs/typescript", "reference/typescript", NODE_GETTING_STARTED),
    "wasm": ("bindings/wasm/README.html", "bindings/wasm/docs", "reference/wasm"),
    "swift": ("bindings/swift/README.html", "bindings/swift/docs"),
    "kotlin": ("bindings/kotlin/README.html", "bindings/kotlin/docs", "kotlin-api"),
}
ERROR_EXAMPLES = (
    "bindings/tests/test_error_matrix.py", "fixtures/errors/matrix.json",
    "bindings/tests/test_errors.py", "bindings/tests/errors.json",
)
TLS_PATH_FIXTURES = ("fixtures/tls-path/backup.ucs", "fixtures/tls-path/bigip.conf")
NODE_CALL_FIXTURE = (
    "bindings/js/test/adaptor/call.test.mjs",
    "bindings/js/test/adaptor/lab.mjs",
    "bindings/js/test/adaptor/worker.fixture.mjs",
)

EXAMPLE_FILES = {
    "swift": (*TLS_PATH_FIXTURES, "bindings/swift/Examples/Consumer/Sources/As3Service/main.swift",
                 "bindings/swift/Examples/Consumer/Package.swift",
              "bindings/swift/Examples/Consumer/Sources/CertificatePath/main.swift",
              "bindings/swift/Examples/Consumer/Sources/Consumer/main.swift", "bindings/swift/Examples/Consumer/Sources/HTTPSListener/main.swift",
              "bindings/swift/Examples/Consumer/Sources/EstatePlanning/main.swift",
              "bindings/swift/Tests/ErrorMatrix/Package.swift",
              "bindings/swift/Tests/ErrorMatrix/Sources/ErrorMatrix/main.swift", *ERROR_EXAMPLES),
    "kotlin": (*TLS_PATH_FIXTURES, "bindings/kotlin/examples/document/BigipAs3Service.kt",
                  "bindings/kotlin/examples/adaptor/BigipCertificatePath.kt",
               "bindings/kotlin/examples/adaptor/BigipCheckedChange.kt", "bindings/kotlin/examples/adaptor/BigipHttpsListener.kt",
               "bindings/kotlin/examples/application/BigipRollout.kt",
               "bindings/kotlin/examples/estate/BigipEstateReaders.kt",
               "bindings/kotlin/test/adaptor/OnboardingTest.kt",
               "bindings/kotlin/test/adaptor/EstateStageTest.kt",
               "bindings/kotlin/test/adaptor/AdaptorTest.kt", "bindings/kotlin/test/errors/ErrorsTest.kt",
               "bindings/kotlin/test/driver/ErrorMatrix.kt", *ERROR_EXAMPLES),
    "java": (*TLS_PATH_FIXTURES, "bindings/java/examples/document/BigipAs3Service.java",
                "bindings/java/examples/adaptor/BigipCheckedChange.java", "bindings/java/examples/adaptor/BigipHttpsListener.java",
             "bindings/java/test/adaptor/OnboardingTest.java",
             "bindings/java/test/adaptor/EstateStageTest.java",
             "bindings/java/examples/adaptor/BigipRecoverReply.java", "bindings/java/examples/BigipConnect.java", "bindings/java/examples/estate/BigipEstateReaders.java", "bindings/java/examples/estate-readers.svg",
             "bindings/java/examples/estate/BigipEstate.java", "bindings/java/examples/estate.svg", "bindings/java/examples/orchestrator/BigipRollout.java", "bindings/java/examples/canary.svg", "bindings/java/examples/adaptor/BigipArchive.java", "bindings/java/examples/adaptor/BigipCertificatePath.java", "bindings/java/examples/driver/BigipTmsh.java", "bindings/java/examples/driver/BigipRest.java", "bindings/java/examples/driver/BigipInspectRest.java", "bindings/java/examples/driver/BigipRestTarget.java",
             "bindings/java/examples/profile/BigipRuleTiming.java", "bindings/java/examples/profile/BigipSampleTiming.java", "bindings/java/examples/profile/BigipSampleConnections.java", "bindings/java/examples/driver/BigipDeclared.java", "bindings/java/examples/secret/BigipSecrets.java", "bindings/java/examples/secret/BigipWriteSecret.java", "bindings/java/examples/driver/BigipTmshChange.java", "bindings/java/examples/transport/BigipDriver.java", "bindings/java/examples/adaptor/BigipPoolMembers.java", "bindings/java/examples/adaptor/BigipMonitorTiming.java", "bindings/java/examples/adaptor/BigipVirtualConfiguration.java", "fixtures/profiler/rule-timing.json",
             "fixtures/archive-objects.scf"),
    "c": (*TLS_PATH_FIXTURES, "bindings/c/examples/document/as3_service.c",
             "bindings/c/tests/driver/error_matrix.c", "bindings/c/tests/adaptor/tls_rollout_test.c",
          "bindings/c/tests/transport/tls_handshake_test.c",
          "bindings/c/examples/adaptor/certificate_path.c",
          "bindings/c/examples/adaptor/checked_change.c", "bindings/c/examples/adaptor/https_listener.c", "bindings/c/examples/connect.h", "bindings/c/examples/estate/estate_readers.c", "bindings/c/examples/estate/estate-readers.svg",
            "bindings/c/examples/estate/estate.c", "bindings/c/examples/estate.svg",
            "bindings/c/examples/orchestrator/rollout.c", "bindings/c/examples/canary.svg", "bindings/c/examples/adaptor/archive.c", "bindings/c/examples/adaptor/tmsh.c", "bindings/c/examples/driver/rest.c", "bindings/c/examples/driver/inspect_rest.c", "bindings/c/examples/driver/rest_target.c", "fixtures/archive-objects.scf",
          "bindings/c/examples/profile/rule_timing.c", "bindings/c/examples/profile/sample_timing.c", "bindings/c/examples/profile/sample_connections.c", "bindings/c/examples/driver/declared.c", "bindings/c/examples/secret/secrets.c", "bindings/c/examples/secret/write_secret.c", "bindings/c/examples/driver/tmsh_change.c", "bindings/c/examples/transport/driver.c", "bindings/c/examples/adaptor/pool_members.c", "bindings/c/examples/adaptor/monitor_timing.c", "bindings/c/examples/adaptor/virtual_configuration.c", "fixtures/profiler/rule-timing.json"),
    "cpp": (*TLS_PATH_FIXTURES, "bindings/cpp/examples/document/as3_service.cpp",
               "bindings/cpp/tests/driver/error_matrix.cpp", "bindings/cpp/tests/adaptor/adaptor_test.cpp",
            "bindings/cpp/tests/adaptor/tls_rollout_test.cpp",
            "bindings/cpp/tests/transport/tls_handshake_test.cpp",
            "bindings/cpp/examples/adaptor/checked_change.cpp", "bindings/cpp/examples/adaptor/https_listener.cpp", "bindings/cpp/examples/connect.hpp", "bindings/cpp/examples/estate/estate_readers.cpp", "bindings/cpp/examples/estate/estate-readers.svg",
            "bindings/cpp/examples/estate/estate.cpp", "bindings/cpp/examples/estate.svg",
            "bindings/cpp/examples/orchestrator/rollout.cpp", "bindings/cpp/examples/canary.svg", "bindings/cpp/examples/adaptor/archive.cpp", "bindings/cpp/examples/adaptor/tmsh.cpp", "bindings/cpp/examples/driver/rest.cpp", "bindings/cpp/examples/driver/inspect_rest.cpp", "bindings/cpp/examples/driver/rest_target.cpp", "fixtures/archive-objects.scf",
            "bindings/cpp/examples/profile/rule_timing.cpp", "bindings/cpp/examples/profile/sample_timing.cpp", "bindings/cpp/examples/profile/sample_connections.cpp", "bindings/cpp/examples/driver/declared.cpp", "bindings/cpp/examples/secret/secrets.cpp", "bindings/cpp/examples/secret/write_secret.cpp", "bindings/cpp/examples/driver/tmsh_change.cpp", "bindings/cpp/examples/transport/driver.cpp", "bindings/cpp/examples/adaptor/certificate_path.cpp", "bindings/cpp/examples/adaptor/pool_members.cpp", "bindings/cpp/examples/adaptor/monitor_timing.cpp", "bindings/cpp/examples/adaptor/virtual_configuration.cpp", "fixtures/profiler/rule-timing.json"),
    "rust": (*TLS_PATH_FIXTURES, "crates/control/tests/error_matrix.rs",
             "crates/control/examples/checked_change.rs", "crates/control/examples/https_listener.rs", "crates/control/examples/inspect_rest.rs", "crates/control/examples/route_catalogue.rs",
             "crates/control/examples/destination.rs", "crates/control/examples/layers.rs",
             "fixtures/profiler/branch-trace.txt", "fixtures/profiler/opcode-probe.jsonl",
             "fixtures/rest-stats.jsonl",
             "crates/control/examples/archive_topology.rs", "crates/control/examples/tmsh_topology.rs",
             "crates/control/examples/rule_timing.rs", "fixtures/profiler/rule-timing.json",
             "crates/control/examples/sample_timing.rs",
             "crates/control/examples/sample_connections.rs",
             "crates/control/examples/declared.rs", "crates/control/examples/secrets.rs", "crates/control/examples/write_secret.rs", "crates/control/examples/tmsh_change.rs",
             "crates/control/examples/pool_members.rs",
             "crates/control/examples/monitor_timing.rs",
             "crates/control/examples/virtual_configuration.rs",
             "crates/control/examples/certificate_path.rs",
             "crates/control/examples/objects.rs",
             "fixtures/archive-objects.scf"),
    "ruby": ("fixtures/tls-path/backup.ucs", "bindings/ruby/examples/document/as3_service.rb",
             "bindings/ruby/examples/adaptor/archive_evidence.rb",
             "bindings/ruby/examples/adaptor/checked_pool_edit.rb", "bindings/ruby/examples/adaptor/https_listener.rb",
             "bindings/ruby/examples/adaptor/prepared_pool_edit.rb",
             "bindings/ruby/test/driver/error_matrix.rb", "bindings/ruby/test/adaptor/errors_fixture.rb", *ERROR_EXAMPLES, "bindings/ruby/examples/model/endpoint.rb", "bindings/ruby/examples/model/monitor_policy.rb",
             "bindings/ruby/examples/estate/estate.rb", "bindings/ruby/examples/estate.svg",
             "bindings/ruby/examples/estate/connected_preview.rb",
             "bindings/ruby/examples/orchestrator/rollout.rb", "bindings/ruby/examples/canary.svg", "bindings/ruby/examples/driver/rest.rb", "bindings/ruby/examples/driver/inspect_rest.rb", "bindings/ruby/examples/driver/rest_target.rb",
             "bindings/ruby/examples/adaptor/certificate_path.rb", "bindings/ruby/examples/adaptor/archive.rb", "bindings/ruby/examples/driver/tmsh.rb",
             "bindings/ruby/examples/profile/timing.rb", "fixtures/profiler/rule-timing.json",
             "bindings/ruby/examples/profile/sample_timing.rb",
             "bindings/ruby/examples/profile/sample_connections.rb",
             "bindings/ruby/examples/driver/declared.rb", "bindings/ruby/examples/secret/secrets.rb", "bindings/ruby/examples/secret/write_secret.rb", "bindings/ruby/examples/driver/tmsh_change.rb", "bindings/ruby/examples/transport/driver.rb",
             "bindings/ruby/examples/adaptor/pool_members.rb",
             "bindings/ruby/examples/adaptor/monitor_timing.rb",
             "bindings/ruby/examples/adaptor/virtual_configuration.rb",
             "fixtures/archive-objects.scf"),
    "wasm": ("bindings/wasm/examples/adaptor/copied-observation.mjs",
             "bindings/wasm/test/adaptor/commit.mjs", "bindings/wasm/test/adaptor/archive.mjs", "bindings/wasm/examples/estate/estate.mjs", "bindings/wasm/examples/estate/estate.html",
             "bindings/wasm/examples/estate.svg", "bindings/wasm/examples/canary.svg",
             "bindings/wasm/examples/model/endpoint.mjs", "bindings/wasm/examples/adaptor/archive.mjs", "bindings/wasm/examples/adaptor/archive.html",
             "bindings/wasm/examples/driver/declared.mjs", "bindings/wasm/examples/secret/secrets.mjs", "bindings/wasm/examples/transport/drivers.mjs", "bindings/wasm/examples/driver/rest-target.mjs",
             "bindings/wasm/examples/profile/timing.mjs", "fixtures/profiler/rule-timing.json",
             "fixtures/archive-objects.scf"),
    "javascript": (*NODE_CALL_FIXTURE, "bindings/js/examples/adaptor/archive-evidence.mts",
                   "bindings/js/examples/adaptor/checked-pool-edit.mts", "bindings/js/examples/adaptor/https_listener.mts", "bindings/js/examples/adaptor/https_listener.mjs",
                   "bindings/js/examples/adaptor/prepared-switch.mts",
                   "bindings/js/examples/adaptor/certificate_path.mts",
                   "bindings/js/examples/estate/estate.mts",
                   "fixtures/tls-path/backup.ucs",
                   "bindings/js/test/adaptor/error-matrix.fixture.mjs", "bindings/js/test/adaptor/errors.fixture.mjs", *ERROR_EXAMPLES, "bindings/js/examples/model/endpoint.mjs", "bindings/js/examples/document/as3.mjs", "bindings/js/examples/document/onboarding.mjs",
                   "bindings/js/examples/adaptor/monitor_policy.mjs",
                   "bindings/js/examples/estate/estate.mjs", "bindings/js/examples/javascript-estate.svg",
                   "bindings/js/examples/driver/rest.mjs", "bindings/js/examples/driver/inspect_rest.mjs", "bindings/js/examples/driver/rest_target.mjs", "bindings/js/examples/adaptor/archive.mjs",
                   "bindings/js/examples/driver/tmsh.mjs",
                   "bindings/js/examples/profile/timing.mjs", "fixtures/profiler/rule-timing.json",
                   "bindings/js/examples/profile/sample_timing.mjs",
                   "bindings/js/examples/profile/sample_connections.mjs",
                   "bindings/js/examples/driver/declared.mjs", "bindings/js/examples/secret/secrets.mjs", "bindings/js/examples/secret/write_secret.mjs", "bindings/js/examples/driver/tmsh_change.mjs", "bindings/js/examples/transport/driver.mjs",
                   "bindings/js/examples/adaptor/certificate_path.mjs", "bindings/js/examples/adaptor/pool_members.mjs",
                   "bindings/js/examples/adaptor/monitor_timing.mjs",
                   "bindings/js/examples/adaptor/virtual_configuration.mjs",
                   "fixtures/archive-objects.scf"),
    "typescript": (*NODE_CALL_FIXTURE, "bindings/js/examples/adaptor/archive-evidence.mts",
                   "bindings/js/examples/adaptor/checked-pool-edit.mts", "bindings/js/examples/adaptor/https_listener.mts", "bindings/js/examples/adaptor/https_listener.mjs",
                   "bindings/js/examples/adaptor/prepared-switch.mts",
                   "fixtures/tls-path/backup.ucs",
                   "bindings/js/test/adaptor/error-matrix.fixture.mjs", "bindings/js/test/adaptor/errors.fixture.mjs", *ERROR_EXAMPLES, "fixtures/profiler/branch-trace.txt", "fixtures/profiler/branch-rule.jsonl", "bindings/js/examples/model/endpoint.mts", "bindings/js/examples/document/as3.mts", "bindings/js/examples/document/onboarding.mts",
                   "bindings/js/examples/adaptor/monitor_policy.mts",
                   "bindings/js/examples/estate/estate.mts", "bindings/js/examples/typescript-estate.svg",
                   "bindings/js/examples/driver/rest.mts", "bindings/js/examples/driver/inspect_rest.mts", "bindings/js/examples/driver/rest_target.mts", "bindings/js/examples/adaptor/archive.mts",
                   "bindings/js/examples/driver/tmsh.mts",
                   "bindings/js/examples/profile/timing.mts", "fixtures/profiler/rule-timing.json",
                   "bindings/js/examples/profile/sample_timing.mts",
                   "bindings/js/examples/profile/sample_connections.mts",
                   "bindings/js/examples/driver/declared.mts", "bindings/js/examples/secret/secrets.mts", "bindings/js/examples/secret/write_secret.mts", "bindings/js/examples/driver/tmsh_change.mts", "bindings/js/examples/transport/driver.mts",
                   "bindings/js/examples/adaptor/certificate_path.mts", "bindings/js/examples/adaptor/pool_members.mts",
                   "bindings/js/examples/adaptor/monitor_timing.mts",
                   "bindings/js/examples/adaptor/virtual_configuration.mts",
                   "fixtures/archive-objects.scf"),
    "tcl": ("fixtures/tls-path/backup.ucs", "bindings/tcl/examples/document/as3_service.tcl",
            "bindings/tcl/examples/adaptor/recover_reply.tcl",
            "bindings/tcl/examples/adaptor/continue_after_timeout.tcl", "bindings/tcl/examples/connect.tcl", "bindings/tcl/examples/adaptor/object.tcl", "bindings/tcl/examples/driver/inspect_rest.tcl",
            "bindings/tcl/examples/adaptor/archive.tcl", "bindings/tcl/examples/driver/rest_target.tcl", "fixtures/archive-objects.scf",
            "bindings/tcl/examples/profile/timing.tcl", "fixtures/profiler/rule-timing.json",
            "bindings/tcl/examples/profile/sample_timing.tcl",
            "bindings/tcl/examples/profile/sample_connections.tcl",
            "bindings/tcl/examples/driver/declared.tcl", "bindings/tcl/examples/secret/secrets.tcl", "bindings/tcl/examples/secret/write_secret.tcl", "bindings/tcl/examples/driver/tmsh_change.tcl",
            "bindings/tcl/examples/transport/driver.tcl",
            "bindings/tcl/examples/adaptor/certificate_path.tcl", "bindings/tcl/examples/adaptor/https_listener.tcl", "bindings/tcl/examples/adaptor/pool_members.tcl",
            "bindings/tcl/examples/adaptor/routed_driver.tcl", "bindings/tcl/examples/adaptor/bash_route.tcl",
            "bindings/tcl/examples/adaptor/monitor_timing.tcl",
            "bindings/tcl/examples/adaptor/virtual_configuration.tcl",
            "bindings/tcl/examples/estate/estate.tcl", "bindings/tcl/examples/estate/plan.tcl",
            "bindings/tcl/examples/orchestrator/rollout.tcl", "bindings/tcl/examples/adaptor/monitor_policy.tcl",
            "bindings/tcl/examples/estate.svg", "bindings/tcl/examples/canary.svg"),
    "go": (*TLS_PATH_FIXTURES, "bindings/go/examples/document/as3-service/main.go",
              "bindings/go/internal/test/errormatrix/main.go",
        "bindings/go/examples/adaptor/checked-change/main.go", "bindings/go/examples/adaptor/https-listener/main.go", "bindings/go/examples/connect/connect.go", "bindings/go/examples/adaptor/certificate-path/main.go", "bindings/go/examples/adaptor/object/main.go",
        "bindings/go/examples/driver/inspect-rest/main.go", "bindings/go/examples/adaptor/archive/main.go", "bindings/go/examples/driver/rest-target/main.go", "fixtures/archive-objects.scf",
        "bindings/go/examples/profile/timing/main.go", "fixtures/profiler/rule-timing.json",
        "bindings/go/examples/profile/sample-timing/main.go",
        "bindings/go/examples/profile/sample-connections/main.go",
        "bindings/go/examples/driver/declared/main.go", "bindings/go/examples/secret/secrets/main.go", "bindings/go/examples/secret/write-secret/main.go", "bindings/go/examples/driver/tmsh-change/main.go", "bindings/go/examples/transport/driver/main.go",
        "bindings/go/examples/adaptor/pool-members/main.go",
        "bindings/go/examples/adaptor/monitor-timing/main.go",
        "bindings/go/examples/adaptor/virtual-configuration/main.go",
        "bindings/go/examples/model/objects/main.go",
        "bindings/go/examples/estate/estate/main.go", "bindings/go/examples/adaptor/managed/main.go",
        "bindings/go/examples/model/monitor/main.go", "bindings/go/examples/go.mod", "bindings/go/examples/estate.svg", "bindings/go/examples/canary.svg",
        "bindings/go/go.mod",
        *(path.relative_to(ROOT).as_posix() for path in sorted((ROOT / "bindings/go").rglob("*.go"))
          if not path.name.endswith("_test.go")
          and not {"examples", "internal"} & set(path.relative_to(ROOT / "bindings/go").parts)),
    ),
    "python": ("bindings/python/examples/adaptor/archive.py", "bindings/python/examples/driver/rest_target.py", "fixtures/archive-objects.scf",
        "bindings/python/examples/profile/timing.py", "fixtures/profiler/rule-timing.json",
        "bindings/python/examples/profile/sample_timing.py",
        "bindings/python/examples/profile/sample_connections.py",
        "bindings/python/examples/driver/declared.py", "bindings/python/examples/secret/agent_secrets.py", "bindings/python/examples/secret/write_secret.py", "bindings/python/examples/driver/tmsh_change.py",
        "bindings/python/examples/adaptor/pool_members.py",
        "bindings/python/examples/adaptor/monitor_timing.py",
        "bindings/python/examples/adaptor/virtual_configuration.py",
        "bindings/python/examples/model/objects.py",
        "bindings/python/examples/estate/estate.py", "bindings/python/examples/layers.py",
        "bindings/python/examples/estate/observed_object.py",
        "bindings/python/examples/adaptor/async_commit.py",
        "bindings/python/examples/adaptor/durable_run.py",
        "bindings/python/examples/adaptor/observe.py", "bindings/python/examples/adaptor/object.py", "bindings/python/examples/driver/inspect_rest.py", "bindings/python/examples/orchestrator/rollout.py",
        "bindings/python/examples/orchestrator/traffic.py",
        "fixtures/tls-path/backup.ucs",
        "bindings/python/examples/estate/typed_deploy.py", "bindings/python/examples/estate/extension.py",
        "bindings/python/examples/adaptor/monitor_policy.py",
        "bindings/python/examples/estate.svg", "bindings/python/examples/canary.svg",
        "fixtures/checkout.scf",
    ),
}
WORKFLOW_INPUTS = ("fixtures/objects/checkout.conf", "fixtures/errors/matrix.json")
ESTATE_FIXTURES = tuple(f"fixtures/estate/{name}" for name in (
    "checkout.scf", "checkout-estate.json", "checkout-rehearsal.json", "checkout-two-site-release.json",
))
PAGE = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<meta name="color-scheme" content="light dark">
<title>{title}</title><link rel="stylesheet" href="{css}"></head>
<body><nav><a href="{home}">BIG-IP control manuals</a></nav><main>{body}</main></body></html>
"""
CSS = """body {{ font: 1rem/1.6 system-ui, sans-serif;
margin: 2rem auto; padding: 0 1.25rem; max-width: 76rem; }}
nav {{ border-bottom: 1px solid var(--manual-border); padding-bottom: .6rem; }}
pre {{ overflow: auto; tab-size: 4; padding: .8rem; }}
img {{ max-width: 100%; height: auto; }}
pre.mermaid[data-rendered] {{ font-family: inherit; }}
code {{ font-size: .9em; }} table {{ border-collapse: collapse; display: block; overflow: auto; }}
td, th {{ border: 1px solid var(--manual-border); padding: .35rem .65rem; text-align: left; }}
""".replace("{{", "{").replace("}}", "}")
EXAMPLE = re.compile(r"^<!-- example: source (\S+) -->$", re.MULTILINE)
SOURCE_LANGUAGES = {
    ".c": "c", ".cpp": "cpp", ".go": "go", ".java": "java", ".mjs": "javascript",
    ".html": "html", ".kt": "kotlin", ".mts": "typescript", ".py": "python", ".rb": "ruby", ".rs": "rust",
    ".scf": "tcl", ".swift": "swift", ".tcl": "tcl",
}


def method_id(tags):
    """The method of a definition term of the Tcl manual: the text of its `b.method`."""
    if not tags or tags[0][0] != "a" or not tags[0][1].get("name", "").isdigit():
        return None
    for tag, attrs, text in tags:
        if tag == "b" and "method" in (attrs.get("class") or "").split():
            return text if re.fullmatch(r"\w+", text) else None
    return None


def relative(path, start):
    return Path(os.path.relpath(path, start)).as_posix()


def example_blocks(path, source):
    """Replace each example directive with a code block that holds the example."""
    def expand(match):
        script = (ROOT / match[1]).resolve()
        if not script.is_relative_to(ROOT) or not script.is_file() or script.suffix not in SOURCE_LANGUAGES:
            raise ValueError(f"{path}: invalid example source {match[1]}")
        language = SOURCE_LANGUAGES[script.suffix]
        program = script.read_text(encoding="utf-8")
        return f"```{language}\n{program.rstrip()}\n```"

    return EXAMPLE.sub(expand, source)


def generated_reference_target(resource, out):
    generated = ROOT / "reference"
    if resource.suffix != ".html" or not resource.is_relative_to(generated):
        return None
    language, *parts = resource.relative_to(generated).parts
    return out / resource.relative_to(ROOT) if parts and language in MANUALS else None


def build_extra_native_manuals(out, resources, ref):
    reference_targets = set()
    typedoc_roots = {(native_binding_docs.NATIVE[language][0],) for language in ("typescript", "wasm")}

    def stage_readme(guide, destination):
        def link(match):
            url = urlsplit(match[1])
            if url.scheme or url.netloc or not url.path:
                return match[0]
            resource = (guide.parent / unquote(url.path)).resolve()
            if resource in resources:
                target = SITE + quote(resources[resource].relative_to(out).as_posix())
            elif generated := generated_reference_target(resource, out):
                reference_targets.add((generated, ""))
                target = SITE + quote(generated.relative_to(out).as_posix())
            elif resource.is_relative_to(ROOT) and resource.relative_to(ROOT).parts[:1] in typedoc_roots:
                relative_path = resource.relative_to(ROOT)
                reference_targets.add((out / relative_path, unquote(url.fragment)))
                target = SITE + quote(relative_path.as_posix())
            elif resource.is_relative_to(ROOT) and resource.exists():
                kind = "tree" if resource.is_dir() else "blob"
                target = f"https://github.com/bitwisecook/bigip-control-rs/{kind}/{ref}/{quote(resource.relative_to(ROOT).as_posix())}"
            else:
                return match[0]
            if url.query:
                target += "?" + url.query
            if url.fragment:
                target += "#" + url.fragment
            return f"]({target})"

        source = re.sub(r"\]\(([^\s()]+)\)", link, guide.read_text(encoding="utf-8"))
        destination.write_text(example_blocks(guide, source), encoding="utf-8")
        return destination

    with TemporaryDirectory(prefix="bigip-node-manuals-") as directory:
        guides = {
            "javascript": ROOT / "bindings/js/README.md",
            "typescript": ROOT / "bindings/js/typescript.md",
            "wasm": ROOT / "bindings/wasm/README.md",
        }
        readmes = {
            language: stage_readme(guide, Path(directory) / f"{language}.md")
            for language, guide in guides.items()
        }
        native_binding_docs.build(out, readmes, decorate=partial(glossary_hovers, out=out))

    # TypeDoc copies the illustrations in native comments to its own media
    # directory. Give those standalone SVGs the same palette as the guides.
    theme_svg = runpy.run_path(str(PYTHON_SOURCE / "diagram_theme.py"))["apply_theme"]
    for root in typedoc_roots:
        for diagram in (out.joinpath(*root) / "media").glob("*.svg"):
            theme_svg(diagram)

    for language in guides:
        directory, _ = native_binding_docs.NATIVE[language]
        for document in (out / directory).rglob("*.html"):
            def local_link(attr, raw):
                if not raw.startswith(SITE):
                    return None
                url = urlsplit(raw.removeprefix(SITE))
                location = out / unquote(url.path)
                if url.path.startswith("typescript-api/") and not location.is_file():
                    raise ValueError(f"{document}: missing shared TypeScript reference {url.path}")
                target = relative(location, document.parent)
                if url.query:
                    target += "?" + url.query
                if url.fragment:
                    target += "#" + url.fragment
                return target

            source = document.read_text(encoding="utf-8")
            document.write_text(html_rewrite.links(source, local_link), encoding="utf-8")
    return reference_targets


@cache
def glossary_definitions(path):
    return json.loads(path.read_text(encoding="utf-8"))


def glossary_hovers(html, out):
    if "glossary.html#term-" not in html:
        return html
    asset = out / PYTHON_MANUAL / "_static/glossary-definitions.json"
    if not asset.is_file():
        return html
    definitions = glossary_definitions(asset)

    def title(href):
        url = urlsplit(href)
        if url.path.endswith("glossary.html"):
            return definitions.get(unquote(url.fragment))
        return None

    return html_rewrite.link_titles(html, title)


def convert(path, destination, resources, ref, out):
    source = path.read_text(encoding="utf-8")
    html = subprocess.run(
        ["pandoc", "--preserve-tabs", "-f", "gfm", "-t", "html5"], input=example_blocks(path, source), text=True,
        check=True, stdout=subprocess.PIPE,
    ).stdout

    def link(attr, raw):
        url = urlsplit(raw)
        if raw.startswith(SITE + PYTHON_MANUAL + "/"):
            native_page = out / unquote(url.path.removeprefix(urlsplit(SITE).path))
            if not native_page.resolve().is_relative_to(out) or not native_page.is_file():
                return None
            target = relative(native_page, destination.parent)
        elif url.scheme or url.netloc or not url.path:
            return None
        else:
            resource = (path.parent / unquote(url.path)).resolve()
            target = resource_link(resource)
            if target is None:
                return None
        if url.query:
            target += "?" + url.query
        if url.fragment:
            target += "#" + url.fragment
        return target

    def resource_link(resource):
        if resource in resources:
            target = relative(resources[resource], destination.parent)
        elif resource.is_relative_to(ROOT) and resource.exists():
            kind = "tree" if resource.is_dir() else "blob"
            target = f"https://github.com/bitwisecook/bigip-control-rs/{kind}/{ref}/{quote(resource.relative_to(ROOT).as_posix())}"
        elif resource.is_relative_to(ROOT) and resource.relative_to(ROOT).parts[0] in SITE_FOLDERS:
            target = relative(out / resource.relative_to(ROOT), destination.parent)
        else:
            return None
        return target

    html = html_rewrite.links(html, link)
    authored_metadata = ROOT / "docs/guides/authored-links.toml"
    has_authored_links = "<!-- diagram: linked " in html or "<!-- example-links: " in html
    if has_authored_links and authored_metadata.is_file() and (out / PYTHON_MANUAL / "index.html").is_file():
        import authored_links

        def authored_target(raw):
            url = urlsplit(raw)
            target = resource_link((ROOT / unquote(url.path)).resolve())
            if target is None:
                raise ValueError(f"{path}: unknown authored link target {raw!r}")
            return f"{target}#{url.fragment}" if url.fragment else target

        html = authored_links.render(html, ROOT, tomllib.loads(authored_metadata.read_text()), authored_target)
    title = next((line[2:].strip() for line in source.splitlines() if line.startswith("# ")), path.stem)
    return escape(title), glossary_hovers(html, out)


def mermaid_scripts(html, destination, out):
    if '<pre class="mermaid"><code>' not in html:
        return html
    directory = out / manual_mermaid.DIRECTORY
    return html + "".join(
        f'<script defer src="{relative(directory / name, destination.parent)}"></script>'
        for name in ("mermaid.tiny.js", "render.js")
    )


def check_coverage():
    exports = (ROOT / "crates/control/src/lib.rs").read_text()
    modules = set(re.findall(r"^pub mod (\w+)[ ;{]", exports, re.M))
    modules.update(re.findall(r"^pub use \w+ as (\w+);", exports, re.M))
    # The table covers top-level modules. Type re-exports have Rustdoc entries.
    for names in re.findall(r"^pub use \w+::\{?([\w, \n]+)\}?;", exports, re.M):
        modules.update(re.findall(r"\b[a-z]\w*\b", names))
    modules.update(re.findall(r"^pub use \w+::(\w+)::\{self,", exports, re.M))
    modules.discard("http")  # The facade also re-exports the external HTTP crate.
    coverage = (ROOT / "bindings/coverage.md").read_text()
    documented = set(re.findall(r"^\| \[([a-z]\w*)\]\(", coverage, re.M))
    if modules != documented:
        raise SystemExit(f"Update the API coverage table for: {', '.join(sorted(modules ^ documented))}")

    operations = binding_coverage.operations()
    documented_operations = set(re.findall(r"^\| `(\w+)` \|", coverage, re.M))
    if operations != documented_operations:
        raise SystemExit(f"Update binding operation coverage for: {', '.join(sorted(operations ^ documented_operations))}")


def pandoc_example_styles():
    with TemporaryDirectory(prefix="bigip-pandoc-") as directory:
        template = Path(directory) / "highlight.html"
        template.write_text("$highlighting-css$\n")

        def stylesheet(theme):
            return subprocess.run(
                ["pandoc", "-f", "gfm", "-t", "html5", "--metadata=title:Examples",
                 f"--template={template}", f"--highlight-style={theme}"],
                input="```python\nprint('example')\n```\n", text=True, check=True, stdout=subprocess.PIPE,
            ).stdout

        return stylesheet("pygments") + "\n@media (prefers-color-scheme: dark) {\n" + stylesheet("breezedark") + "\n}\n"


@cache
def check_reference_target(target, anchor):
    if not target.is_file() or (anchor and f'id="{anchor}"' not in target.read_text()):
        raise SystemExit(f"API reference is missing {target.name}{'#' + anchor if anchor else ''}")


def build_python_manual(out):
    with TemporaryDirectory(prefix="bigip-sphinx-") as directory:
        staging = Path(directory)
        sources = staging / "sources"
        shutil.copytree(PYTHON_SOURCE, sources)
        shutil.copytree(ROOT / "bindings/diagrams", sources / "diagrams")
        links = tomllib.loads((sources / "reference-links.toml").read_text())
        for diagram_name, nodes in links["diagram"].items():
            diagram = sources / "diagrams" / f"{diagram_name}.dot"
            source_name = links.get("diagram_sources", {}).get(diagram_name, diagram_name)
            source_diagram = ROOT / "bindings/diagrams" / f"{source_name}.dot"
            graph = source_diagram.read_text().rstrip()
            attributes = []
            for node, reference in nodes.items():
                symbol, _, member = reference.partition("#")
                qualified = f"bigip_control.{symbol}"
                anchor = f"{qualified}.{member}" if member else qualified
                filename = links["api_filenames"].get(qualified, qualified)
                url = json.dumps(f"../api/{filename}.html#{anchor}")
                attributes.append(f'    {node} [URL={url}, target="_top"];')
            diagram.write_text(graph.removesuffix("}") + "\n".join(attributes) + "\n}\n")

        shutil.copyfile(ROOT / "docs/glossary.rst", sources / "glossary.rst")
        examples = sources / "examples"
        examples.mkdir()
        family_sources = tomllib.loads((sources / "coverage.toml").read_text())["families"]
        python_examples = (*EXAMPLE_FILES["python"], *(family["source"] for family in family_sources.values()))
        example_inputs = {entry for family in family_sources.values() for entry in family.get("inputs", [])}
        for entry in sorted(example_inputs):
            source = ROOT / entry
            shutil.copyfile(source, examples / source.name)
        for entry in python_examples:
            source = ROOT / entry
            if source.suffix == ".py":
                shutil.copyfile(source, examples / source.name)
            elif source.suffix == ".svg":
                shutil.copyfile(out / entry, examples / source.name)
        import ast
        stub = ROOT / "bindings/python/python/bigip_control/__init__.pyi"
        api = ast.parse(stub.read_text(encoding="utf-8"), filename=str(stub))
        async_methods = [
            f"bigip_control.{cls.name}.{method.name}"
            for cls in api.body if isinstance(cls, ast.ClassDef)
            for method in cls.body if isinstance(method, ast.AsyncFunctionDef)
        ]
        (sources / "declared_async_methods.json").write_text(json.dumps(sorted(async_methods)))
        observation_generator = runpy.run_path(str(PYTHON_SOURCE / "native_observations.py"))
        observation_generator["stage"](ROOT, sources)
        edit_generator = runpy.run_path(str(PYTHON_SOURCE / "native_edits.py"))
        edit_generator["stage"](ROOT, sources)
        word_generator = runpy.run_path(str(PYTHON_SOURCE / "native_words.py"))
        word_generator["stage"](ROOT, sources)
        subprocess.run(
            [sys.executable, "-m", "sphinx", "-W", "-b", "html", "-d", str(staging / "doctrees"),
             "-D", "bigip_manual_root=../", str(sources), str(out / PYTHON_MANUAL)],
            check=True,
        )


def build_tcl_manual(out):
    target = out / TCL_MANUAL / "index.html"
    target.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [os.environ.get("BIGIP_TCLSH", "tclsh"), str(ROOT / "tools/render-tcl-manual.tcl"),
         str(TCL_SOURCE), str(target.parent)],
        check=True,
    )
    html = target.read_text(encoding="utf-8")
    html = html.replace('<body><div class="doctools">', '<body><div class="doctools">'
                        '<p><a href="../index.html">All manuals</a> · '
                        '<a href="../bindings/tcl/docs/index.html">Tcl guide and catalogues</a></p>', 1)
    theme = '<meta name="color-scheme" content="light dark"><link rel="stylesheet" href="../style.css">'
    for page in target.parent.glob("*.html"):
        if page == target:
            text = html
        else:
            text = html_rewrite.add_id(page.read_text(encoding="utf-8"), "dt", method_id)
        text = html_rewrite.replace(text, "pre", "doctools_example", lambda code: highlighted_code("Tcl", code))
        themed = text.replace("</head>", theme + "</head>", 1)
        page.write_text(glossary_hovers(themed, out), encoding="utf-8")


def build_go_manual(out):
    location = out / GO_MANUAL
    location.mkdir(parents=True, exist_ok=True)
    symbols = json.loads(subprocess.run(
        ["go", "run", str(ROOT / "tools/render-go-manual.go"), str(GO_SOURCE.parent)],
        check=True, stdout=subprocess.PIPE,
    ).stdout)

    def format_entry(entry):
        return entry["HTML"] + (highlighted_code("Go", entry["Declaration"]) if entry["Declaration"] else "")

    # Each package of a layer has a folder, such as adaptor or driver/rest.
    packages = sorted(name.removesuffix("/index") for name in symbols if name.endswith("/index"))
    for name, page in symbols.items():
        entry = page["Entry"]
        title = escape(entry["Name"])
        body = f"<h1>{title}</h1>" + format_entry(entry)
        folder, _, symbol_name = name.rpartition("/")
        up = "../" * (name.count("/") + 1)
        if name == "index":
            example = (ROOT / "bindings/go/examples/adaptor/managed/main.go").read_text(encoding="utf-8")
            body += ('<p><a href="../bindings/go/docs/index.html">Go guide and catalogues</a></p>'
                     "<h2>Read a managed snapshot</h2>"
                     "<p>The arguments are the path of the SCF and the full path of a virtual server.</p>"
                     + highlighted_code("Go", example))
            body += "<h2>Packages</h2><ul>"
            body += "".join(f'<li><a href="{package}/index.html">{package}</a></li>' for package in packages) + "</ul>"
        if symbol_name == "index":
            prefix = f"{folder}/" if folder else ""
            body += "<h2>Types</h2><ul>"
            body += "".join(f'<li><a href="{symbol.removeprefix(prefix)}.html">{symbol.removeprefix(prefix)}</a></li>'
                            for symbol in sorted(symbols)
                            if symbol.startswith(prefix) and "/" not in symbol.removeprefix(prefix)
                            and symbol != name) + "</ul>"
        if name != "index":
            body += f'<p><a href="{up[3:]}index.html">Go package index</a></p>'
        for member in page["Members"] or ():
            label = escape(member["Name"])
            body += f'<h2 id="{label}">{label}</h2>' + format_entry(member)
        (location / f"{name}.html").parent.mkdir(parents=True, exist_ok=True)
        (location / f"{name}.html").write_text(
            PAGE.format(title=title, body=glossary_hovers(body, out),
                        css=f"{up}style.css", home=f"{up}index.html"), encoding="utf-8",
        )


DOCC_DIRECTORY_ROUTE = (
    '<script id="bigip-docc-directory-route">'
    'if (location.pathname.endsWith("/index.html")) {'
    'history.replaceState(history.state, "", '
    'location.pathname.slice(0, -"index.html".length) + location.search + location.hash);'
    '}</script>'
)


def normalise_docc_routes(directory):
    """DocC resolves directory routes to data files, including on an offline HTTP server."""
    for page in directory.rglob("index.html"):
        source = page.read_text(encoding="utf-8")
        if "bigip-docc-directory-route" in source:
            continue
        amended, count = re.subn(r"<head(?:\s[^>]*)?>", lambda match: match[0] + DOCC_DIRECTORY_ROUTE,
                                 source, count=1, flags=re.IGNORECASE)
        if not count:
            raise ValueError(f"{page}: cannot find the DocC page head")
        page.write_text(amended, encoding="utf-8")


def link_staged_reference_guides(out, references):
    """Add authored guide links to the staged DocC and Dokka entry points."""
    for language, (entry, _) in references.items():
        if language == "swift":
            normalise_docc_routes(out / "swift-api")
        guides = (("Getting started", f"bindings/{language}/docs/getting-started.html"),)
        if language == "swift":
            guides = tuple(
                (label, f"swift-api/documentation/bigipadaptor/{topic}/index.html")
                for label, topic in (
                    ("Getting started", "gettingstarted"),
                    ("Estate", "estate"),
                    ("Workloads", "workloads"),
                    ("Onboarding", "onboarding"),
                )
            )
        guides += (
            ("Architecture", "docs/design/layers.html"),
            ("Errors and recovery", f"bindings/{language}/docs/errors-and-recovery.html"),
            ("Full manual", MANUALS[language][0]),
        )
        links = "".join(
            f'<a href="{escape(relative(out / guide, entry.parent))}">{label}</a>'
            for label, guide in guides
        )
        nav = (
            '<nav id="bigip-guide-links" aria-label="BIG-IP guides" '
            'style="color-scheme:light dark;display:flex;flex-wrap:wrap;gap:.5rem 1rem;'
            'padding:.75rem 1rem;background:light-dark(#edf5fc,#172534)">'
            '<style>#bigip-guide-links a{color:light-dark(#005783,#9ad8ff)}</style>'
            f'{links}</nav>'
        )
        source = entry.read_text(encoding="utf-8")
        previous = r'<nav id="bigip-guide-links"[^>]*>.*?</nav>'
        amended, count = re.subn(previous, lambda _: nav, source, count=1, flags=re.DOTALL)
        if not count:
            container = (r'<div\b[^>]*\bid="content"[^>]*>'
                         if language == "kotlin" else r"<body\b[^>]*>")
            amended, count = re.subn(container, lambda match: match[0] + nav, source, count=1)
        if not count:
            raise ValueError(f"{entry}: cannot find the native manual entry container")
        if amended != source:
            entry.write_text(amended, encoding="utf-8")


def build(out, ref, rustdoc, python_docs, tcl_docs, go_docs, extra_docs=False, api_inventory=None):
    check_coverage()
    if not shutil.which("pandoc"):
        raise SystemExit("Install Pandoc to render the binding manuals (make docs)")
    out.mkdir(parents=True, exist_ok=True)
    manual_mermaid.stage(out)
    staged_references = {
        language: (out / entry, label)
        for language, entry, label in (
            ("swift", "swift-api/documentation/index.html", "Native Swift API reference (DocC)"),
            ("kotlin", "kotlin-api/index.html", "Native Kotlin API reference (Dokka)"),
        ) if (out / entry).is_file()
    }
    sources = sorted(path for folder in MANUAL_FOLDERS for path in (ROOT / folder).rglob("*.md"))
    sources += [ROOT / "docs/build-bindings.md", ROOT / "docs/native-tools.md", ROOT / "docs/plan.md"]
    pages = {path: out / path.relative_to(ROOT).with_suffix(".html") for path in sources}
    pages[ROOT / "bindings/README.md"] = out / "index.html"
    assets = {path: out / path.relative_to(ROOT)
              for folder in MANUAL_FOLDERS for path in (ROOT / folder).rglob("*")
              if path.is_file() and path.suffix.lower() in DOC_IMAGES}
    if python_docs:
        for path in (ROOT / "bindings/python/examples").rglob("*.py"):
            assets[path] = out / path.relative_to(ROOT)
        for directory in ("bindings/diagrams", "docs/guides"):
            for path in (ROOT / directory).rglob("*.dot"):
                assets[path] = out / path.relative_to(ROOT)
    for path in (ROOT / DESIGN_FOLDER / "diagrams").rglob("*"):
        if path.is_file():
            assets[path] = out / path.relative_to(ROOT)
    for entry in (*WORKFLOW_INPUTS, *ESTATE_FIXTURES, *(entry for paths in EXAMPLE_FILES.values() for entry in paths)):
        if (ROOT / entry).is_file():
            assets[ROOT / entry] = out / entry
    for path, dest in assets.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest)
    scenarios = binding_scenarios.render(out)
    diagrams = runpy.run_path(str(PYTHON_SOURCE / "diagram_theme.py"))
    for target in set((assets | scenarios).values()):
        if target.suffix == ".svg":
            diagrams["apply_theme"](target)
    resources = pages | assets | scenarios
    if python_docs:
        build_python_manual(out)
        resources[PYTHON_SOURCE / "index.rst"] = out / PYTHON_MANUAL / "index.html"
        resources[ROOT / "docs/glossary.rst"] = out / PYTHON_MANUAL / "glossary.html"
    else:
        resources[PYTHON_SOURCE / "index.rst"] = pages[ROOT / "bindings/python/docs/index.md"]
    for entry, _ in staged_references.values():
        native_binding_docs.declare_colour_schemes(
            out / entry.relative_to(out).parts[0], decorate=partial(glossary_hovers, out=out),
        )
    if tcl_docs:
        build_tcl_manual(out)
        resources[TCL_SOURCE] = out / TCL_MANUAL / "index.html"
    else:
        resources[TCL_SOURCE] = pages[ROOT / "bindings/tcl/docs/index.md"]
    if go_docs:
        build_go_manual(out)
        resources[GO_SOURCE] = out / GO_MANUAL / "index.html"
    else:
        resources[GO_SOURCE] = pages[ROOT / "bindings/go/docs/index.md"]
    reference_targets = build_extra_native_manuals(out, resources, ref) if extra_docs else ()
    theme = (PYTHON_SOURCE / "_static/manual-theme.css").read_text(encoding="utf-8")
    (out / "style.css").write_text(theme + diagrams["DIAGRAM_CSS"] + CSS + pandoc_example_styles() + example_styles(), encoding="utf-8")
    (out / ".nojekyll").touch()
    for path, dest in pages.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        title, html = convert(path, dest, resources, ref, out)
        if python_docs and path == ROOT / "bindings/python/docs/index.md":
            html = html.replace("</h1>", f'</h1><p><a href="{relative(out / PYTHON_MANUAL / "index.html", dest.parent)}">'
                                'Python API reference and search (Sphinx)</a></p>', 1)
        if extra_docs:
            for language, (directory, entry) in native_binding_docs.NATIVE.items():
                if dest == out / MANUALS[language][0]:
                    href = relative(out / directory / entry, dest.parent)
                    html = html.replace("</h1>", f'</h1><p><a href="{href}">Native API reference</a></p>', 1)
                    if language == "wasm":
                        rust = relative(out / directory / "bigip_control_wasm/index.html", dest.parent)
                        html += f'<p><a href="{rust}">Rust WebAssembly exports</a></p>'
            if dest == out / "index.html":
                labels = {
                    "c": "C (Doxygen)", "cpp": "C++ (Doxygen)", "ruby": "Ruby (RDoc)",
                    "java": "Java (Javadoc)", "javascript": "JavaScript (TypeDoc)",
                    "typescript": "TypeScript (TypeDoc)", "wasm": "WebAssembly browser binding (TypeDoc)",
                }
                html += "<h2>Native API references</h2><ul>"
                for language, (directory, entry) in native_binding_docs.NATIVE.items():
                    html += f'<li><a href="{directory}/{entry}">{labels[language]}</a></li>'
                html += "</ul>"
        if api_inventory and path == ROOT / "bindings/coverage.md":
            inventory = relative(out / "coverage/index.html", dest.parent)
            html = html.replace("</h1>", f'</h1><p><a href="{inventory}">Full API inventory</a></p>', 1)
        for language, (entry, label) in staged_references.items():
            if dest in {out / MANUALS[language][0], out / "index.html"}:
                href = relative(entry.parent, dest.parent) + "/" if language == "swift" else relative(entry, dest.parent)
                reference_link = f'<p><a href="{href}">{label}</a></p>'
                if dest == out / MANUALS[language][0]:
                    html = html.replace("</h1>", f"</h1>{reference_link}", 1)
                else:
                    html += reference_link
        if rustdoc and dest == out / MANUALS["rust"][0]:
            api = relative(out / "rustdoc/bigip_control/index.html", dest.parent)
            html += f'<p><a href="{api}">Generated Rust API documentation</a></p>'
        html = mermaid_scripts(html, dest, out)
        dest.write_text(PAGE.format(title=title, body=html,
                                    css=relative(out / "style.css", dest.parent),
                                    home=relative(out / "index.html", dest.parent)))
    link_staged_reference_guides(out, staged_references)
    if rustdoc:
        cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
        shutil.copytree(cargo / "doc", out / "rustdoc", dirs_exist_ok=True, ignore=shutil.ignore_patterns("*.json"))
        native_binding_docs.declare_colour_schemes(out / "rustdoc", decorate=partial(glossary_hovers, out=out))
        # A re-exported package has no all.html. Its sidebar must link to the page of the package that exports it.
        for page in (out / "rustdoc").glob("bigip_*/*/index.html"):
            if not (page.parent / "all.html").exists():
                text = page.read_text(encoding="utf-8")
                page.write_text(text.replace('href="all.html"', 'href="../all.html"'), encoding="utf-8")

    native_references = {
        "Rust": ("rustdoc", rustdoc), "Python": (PYTHON_MANUAL, python_docs),
        "Tcl": (TCL_MANUAL, tcl_docs), "Go": (GO_MANUAL, go_docs),
        **{language: (native_binding_docs.NATIVE[render_rest_usage.reference_slug(language)][0], extra_docs)
           for language in ("Ruby", "JavaScript", "TypeScript", "C", "C++", "Java")},
    }

    native_references[render_archive_reference.BROWSER] = (native_binding_docs.NATIVE["wasm"][0], extra_docs)
    verify_native_target = cache(check_reference_target)

    def render_reference(language):
        location = out / f"reference/{render_archive_reference.language_slug(language)}"

        def reference_page(path, title, body, api=None):
            dest = location / path
            directory, enabled = native_references[language]
            if api and enabled:
                label, symbol, member = api
                if language == "Python":
                    target = out / PYTHON_MANUAL / "api" / f"{symbol}.html"
                    anchor = f"{symbol}.{member}" if member else ""
                else:
                    target = out / directory / f"{symbol}.html"
                    anchor = member
                verify_native_target(target, anchor)
                fragment = f"#{anchor}" if anchor else ""
                body += f'<p><a href="{relative(target, dest.parent)}{fragment}">{escape(label)}</a></p>'
            if language == "Python":
                def site_link(path):
                    return relative(out / path, dest.parent)

                def native_link(symbol, member=None):
                    qualified = f"bigip_control.{symbol}"
                    page = out / PYTHON_MANUAL / "api" / f"{qualified}.html"
                    anchor = f"{qualified}.{member}" if member else qualified
                    verify_native_target(page, anchor)
                    return f"{relative(page, dest.parent)}#{anchor}"

                body = python_catalogue_docs.decorate(path, body, site_link, native_link if enabled else None)
                body = glossary_hovers(body, out)
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(PAGE.format(title=escape(title), body=body,
                                        css=relative(out / "style.css", dest.parent),
                                        home=relative(out / "index.html", dest.parent)))

        if language != render_archive_reference.BROWSER:
            count = render_tcl_reference.render(ROOT, language, reference_page)
            if language == "Python":
                for old, current in render_tcl_reference.python_tmsh_aliases(ROOT).items():
                    legacy = location / old
                    # A case-insensitive tree already uses this spelling for another topic.
                    if not legacy.exists():
                        href = escape(relative(location / current, legacy.parent), quote=True)
                        legacy.write_text(
                            '<!doctype html><meta charset="utf-8">'
                            f'<meta http-equiv="refresh" content="0; url={href}">'
                            f'<link rel="canonical" href="{href}"><p><a href="{href}">Open the tmsh topic</a></p>'
                        )
            return count

        def browser_page(path, title, body, parent, api=None):
            reference_page(path, title,
                           f'<p><a href="{parent}">Reference index</a></p><h1>{escape(title)}</h1>{body}', api)

        render_archive_reference.render(ROOT, language, browser_page)
        return sum(1 for _ in location.rglob("*.html"))

    reference_count = sum(render_reference(language) for language in render_tcl_reference.REST_REFERENCE_LANGUAGES)
    reference_count += render_reference(render_archive_reference.BROWSER)
    for target, anchor in sorted(reference_targets):
        check_reference_target(target, anchor)
    print(f"Rendered {len(pages)} manual pages and {reference_count} language-specific management reference pages into {out}")


def build_inventory(out, rustdoc_json, rest_requests=None, rest_https_requests=(), *, ref="main"):
    data = binding_coverage.load_inventory(rustdoc_json, out, rest_requests, rest_https_requests)
    directory = out / "coverage"
    directory.mkdir(exist_ok=True)
    (directory / "inventory.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    totals = {}
    for value in data["items"].values():
        family = value["family"]
        totals[family] = totals.get(family, 0) + 1
    body = ('<h1>Native binding coverage</h1>'
            '<p>This page shows the size of the Rust API and of the catalogues, the drivers that can read '
            'each group of items, and the native reference of each language.</p>'
            '<p><a href="inventory.json">Download the complete inventory</a></p>'
            '<h2>Inventory</h2><ul>')
    body += "".join(f"<li>{escape(name)} · {count}</li>" for name, count in sorted(totals.items()))
    body += "</ul>"
    availability = Counter((item["family"], item["driver"]) for item in data["items"].values()
                           if "driver" in item)
    body += ("<h2>Driver availability</h2>"
             "<p>Inspection sends a REST request and returns the response as it is. It does not check the "
             "type of the response. A catalogue-only item has a reference, but no function that calls it. "
             "The fields of an archive depend on the contents of the snapshot.</p>"
             "<table><thead><tr><th>Family</th><th>Driver support</th><th>Items</th></tr></thead><tbody>")
    for (family, driver), count in sorted(availability.items()):
        body += f"<tr><td>{escape(family)}</td><td>{escape(driver)}</td><td>{count}</td></tr>"
    body += ('</tbody></table><h2 id="unavailable-drivers">Unavailable drivers by language</h2>'
             '<p>A language cannot use these drivers. The link gives the reason.</p>')
    body += "<table><thead><tr><th>Language</th><th>Driver family</th><th>Items</th><th>Availability</th></tr></thead><tbody>"
    for entry in data["unavailable"]:
        manual = escape("../" + entry["manual"], quote=True)
        keys = entry.get("item_keys")
        detail = ""
        if keys is not None:
            detail = "<details><summary>Inventory items</summary><ul>" + "".join(
                f"<li><code>{escape(item)}</code></li>" for item in keys
            ) + "</ul></details>"
        body += (f"<tr><td>{escape(entry['language'])}</td><td>{escape(entry['family'])}</td>"
                 f"<td>{entry['items']}</td><td><a href=\"{manual}\">{escape(entry['reason'])}</a>{detail}</td></tr>")
    body += "</tbody></table>"

    def source_href(path):
        location = out / path
        if location.is_file():
            return "../" + quote(path)
        repo = "https://github.com/bitwisecook/bigip-control-rs"
        return f"{repo}/blob/{quote(ref, safe='')}/{quote(path)}"

    body += "<h2>Native references</h2>"
    body += ("<table><thead><tr><th>Language</th><th>Inventory item</th><th>Native member</th>"
             "<th>Example</th></tr></thead><tbody>")
    for language, records in data["covered"].items():
        for item, record in records.items():
            path = escape("../" + record["manual"], quote=True)
            example = escape(source_href(record["example"]), quote=True)
            body += (
                f"<tr><td>{escape(language)}</td><td><code>{escape(item)}</code></td>"
                f'<td><a href="{path}">{escape(record["symbol"])}</a></td>'
                f'<td><a href="{example}">Example source</a></td></tr>'
            )
    body += "</tbody></table>"
    (directory / "index.html").write_text(
        PAGE.format(title="Native binding coverage", body=body, css="../style.css", home="../index.html"),
        encoding="utf-8",
    )
    index = out / "index.html"
    index.write_text(index.read_text().replace("</main>",
        '<p><a href="coverage/index.html">Native binding coverage</a></p></main>'))


def pack_manuals(site, out, python_docs, tcl_docs, go_docs, extra_docs=False):
    out.mkdir(parents=True, exist_ok=True)
    downloads = site / "downloads"
    downloads.mkdir(exist_ok=True)
    links = []
    swift_root = site / "swift-api"
    swift_base = urlsplit(SITE).path + "swift-api/"
    dokka_loader = site / "kotlin-api/scripts/navigation-loader.js"
    dokka_navigation = site / "kotlin-api/navigation.html"
    glossary = site / PYTHON_MANUAL / "glossary.html"
    hosted_glossary = urlsplit(SITE + glossary.relative_to(site).as_posix())
    for language, entries in MANUALS.items():
        native = {"python": (PYTHON_MANUAL, python_docs), "tcl": (TCL_MANUAL, tcl_docs), "go": (GO_MANUAL, go_docs)}
        directory, enabled = native.get(language, ("", False))
        if directory and not enabled:
            entries = tuple(entry for entry in entries if entry != directory)
        first = f"{directory}/index.html" if enabled else entries[0]
        if extra_docs and language in native_binding_docs.NATIVE:
            directory, index = native_binding_docs.NATIVE[language]
            entries = (*entries, directory)
            first = f"{directory}/{index}"
        swift_docc = language == "swift" and (swift_root / "documentation/index.html").is_file()
        body = f'<p><a href="{first}">Open the {language} manual</a></p>'
        if swift_docc:
            entries = (*entries, "swift-api")
            body += (
                '<p>The native Swift reference loads its data over HTTP. From the extracted manual '
                'directory, start a local server:</p>'
                '<pre><code>python3 -m http.server 8000 --bind 127.0.0.1</code></pre>'
                '<p>Open <a href="http://127.0.0.1:8000/">the local manual</a>. '
                'Then select <a href="swift-api/documentation/">Native Swift API reference (DocC)</a>.</p>'
            )
        paths = {site / "style.css"}
        if (revision := site / "source-revision.txt").is_file():
            paths.add(revision)
        examples = EXAMPLE_FILES.get(language, ())
        fixtures = ESTATE_FIXTURES if examples else ()
        shared_docs = (
            "docs/guides", DESIGN_FOLDER, "bindings/diagrams", "bindings/protocol/docs",
            "bindings/coverage.html", "coverage", "docs/build-bindings.html", "docs/native-tools.html",
        )
        if python_docs:
            shared_docs += (f"{PYTHON_MANUAL}/glossary.html", f"{PYTHON_MANUAL}/_static")
            if language == "python":
                shared_docs += ("bindings/python/examples",)
        for entry in (*entries, *examples, *WORKFLOW_INPUTS, *fixtures, *shared_docs):
            path = site / entry
            if path.is_dir():
                paths.update(p for p in path.rglob("*") if p.is_file())
            elif path.is_file():
                paths.add(path)
        if language == "python":
            reference = site / "reference/python"
            paths.difference_update(reference / alias for alias in render_tcl_reference.python_tmsh_aliases(ROOT))
        portable_dokka_loader = None
        if language == "kotlin" and {dokka_loader, dokka_navigation} <= paths:
            loader = dokka_loader.read_text(encoding="utf-8")
            fetch = "fetch(pathToRoot + 'navigation.html')\n      .then((response) => response.text())"
            if loader.count(fetch) == 1:
                # A browser can load a local script even when it refuses a file URL fetch.
                # Keep Dokka's existing sidebar and link rebasing code in that script.
                navigation = json.dumps(dokka_navigation.read_text(encoding="utf-8"))
                portable_dokka_loader = loader.replace(fetch, f"Promise.resolve({navigation})", 1)
                paths.remove(dokka_navigation)
        filename = f"bigip-control-manuals-{language}-{VERSION}.zip"
        with zipfile.ZipFile(out / filename, "w", zipfile.ZIP_DEFLATED) as archive:
            document = PAGE.format(title=f"BIG-IP {language} manual",
                                   body=body,
                                   css="style.css", home=SITE)
            archive.writestr("index.html", document)
            for path in sorted(paths):
                name = path.relative_to(site).as_posix()
                if path == dokka_loader and portable_dokka_loader is not None:
                    archive.writestr(name, portable_dokka_loader)
                    continue
                if path.suffix != ".html":
                    archive.write(path, name)
                    continue

                swift_page = swift_docc and path.is_relative_to(swift_root)

                def cross_manual_link(attr, raw):
                    url = urlsplit(raw)
                    if (attr == "href" and glossary in paths
                            and url._replace(query="", fragment="") == hosted_glossary):
                        link = quote(relative(glossary, path.parent))
                        return urlunsplit(("", "", link, url.query, url.fragment))
                    if url.scheme or url.netloc or not url.path:
                        return None
                    if swift_page and url.path.startswith(swift_base):
                        target = swift_root / unquote(url.path.removeprefix(swift_base))
                        link = quote(relative(target, path.parent))
                        if url.path.endswith("/"):
                            link += "/"
                        return urlunsplit(("", "", link, url.query, url.fragment))
                    target = (path.parent / unquote(url.path)).resolve()
                    if not target.is_relative_to(site) or target in paths or target == site / "index.html":
                        return None
                    absolute = SITE + quote(target.relative_to(site).as_posix())
                    if url.query:
                        absolute += "?" + url.query
                    if url.fragment:
                        absolute += "#" + url.fragment
                    return absolute

                page = path.read_text()
                if swift_page:
                    # DocC uses the same base for its router, JSON and lazy JavaScript assets.
                    base = json.dumps(relative(swift_root, path.parent) + "/")
                    # Resolve icons before the client router changes the current route.
                    initial_base = (
                        f"var baseUrl = new URL({base}, window.location.href).pathname;"
                        "document.querySelectorAll('link[rel=icon],link[rel=mask-icon]').forEach(icon => {"
                        "icon.href = new URL(icon.getAttribute('href'), document.baseURI).href;"
                        "});"
                    )
                    page = page.replace(f"var baseUrl = {json.dumps(swift_base)}", initial_base)
                archive.writestr(name, html_rewrite.links(page, cross_manual_link))
        shutil.copyfile(out / filename, downloads / filename)
        links.append(f'<li><a href="downloads/{filename}">{language}</a></li>')
    index = site / "index.html"
    listing = '<h2>Download the manuals</h2><ul>' + "".join(links) + "</ul>"
    index.write_text(index.read_text().replace("</main>", listing + "</main>"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--ref", default="main")
    parser.add_argument("--rustdoc", action="store_true")
    parser.add_argument("--packs", type=Path)
    parser.add_argument("--python-docs", action="store_true")
    parser.add_argument("--tcl-docs", action="store_true")
    parser.add_argument("--go-docs", action="store_true")
    parser.add_argument("--extra-native-docs", action="store_true")
    parser.add_argument("--api-inventory", type=Path)
    parser.add_argument("--rest-https-requests", type=Path, action="append", default=[],
                        help="include a verified loopback HTTPS report for a language runtime")
    parser.add_argument("--rest-requests", type=Path)
    args = parser.parse_args()
    if args.rest_https_requests and not args.api_inventory:
        parser.error("--rest-https-requests requires --api-inventory")
    site = args.out.resolve()
    build(site, args.ref, args.rustdoc, args.python_docs, args.tcl_docs, args.go_docs,
          args.extra_native_docs, args.api_inventory)
    if args.api_inventory:
        build_inventory(site, args.api_inventory, args.rest_requests, args.rest_https_requests, ref=args.ref)
    if args.packs:
        pack_manuals(site, args.packs.resolve(), args.python_docs, args.tcl_docs, args.go_docs, args.extra_native_docs)
