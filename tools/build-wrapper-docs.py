#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render the existing language manuals into a portable GitHub Pages site."""

import argparse
from collections import Counter
from functools import cache
from html import escape, unescape
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib
import zipfile
from urllib.parse import quote, unquote, urlsplit

from manual_examples import example_styles, highlighted_code
import native_wrapper_docs
import render_rest_usage
import wrapper_coverage
import wrapper_scenarios
import render_archive_reference
import render_tcl_reference

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
SITE = "https://bitwisecook.github.io/bigip-control-rs/"
PYTHON_SOURCE = ROOT / "bindings/python/docs/api"
PYTHON_MANUAL = "python-api"
TCL_SOURCE = ROOT / "bindings/tcl/bigip.man"
TCL_MANUAL = "tcl-api"
GO_SOURCE = ROOT / "bindings/go/doc.go"
GO_MANUAL = "go-api"
MANUAL_FOLDERS = ("bindings", "crates/bigip-control/docs", "docs/guides")
# Pages link to these generated folders as if the site were the repository.
SITE_FOLDERS = {"coverage", "reference", "rustdoc", PYTHON_MANUAL, TCL_MANUAL, GO_MANUAL,
                *(folder for folder, _ in native_wrapper_docs.NATIVE.values())}
REFERENCE_LANGUAGES = render_tcl_reference.MANAGED_REFERENCE_LANGUAGES
MANUALS = {
    "rust": ("crates/bigip-control/docs/index.html", "crates/bigip-control/docs", "reference/rust", "rustdoc"),
    "python": ("bindings/python/docs/index.html", "bindings/python/docs", "reference/python", PYTHON_MANUAL),
    "go": ("bindings/go/docs/index.html", "bindings/go/docs", "reference/go", GO_MANUAL),
    "c": ("bindings/c/docs/index.html", "bindings/c/docs", "reference/c"),
    "cpp": ("bindings/cpp/docs/index.html", "bindings/cpp/docs", "reference/cpp"),
    "tcl": ("bindings/tcl/docs/index.html", "reference/tcl", TCL_MANUAL),
    "ruby": ("bindings/ruby/docs/index.html", "bindings/ruby/docs", "reference/ruby"),
    "java": ("bindings/java/docs/index.html", "bindings/java/docs", "reference/java"),
    "javascript": ("bindings/js/README.html", "bindings/js/docs/javascript", "reference/javascript", "bindings/js/index.mjs",
                   "bindings/js/management.mjs"),
    "typescript": ("bindings/js/typescript.html", "bindings/js/docs/typescript", "reference/typescript", "bindings/js/index.mjs",
                   "bindings/js/management.mjs", "bindings/js/index.d.mts", "bindings/js/management.d.mts"),
    "wasm": ("bindings/wasm/README.html", "bindings/wasm/docs", "reference/wasm"),
}
EXAMPLE_FILES = {
    "java": ("bindings/java/examples/BigipEstateReaders.java", "bindings/java/examples/estate-readers.svg",
             "bindings/java/examples/BigipEstate.java", "bindings/java/examples/estate.svg", "bindings/java/examples/BigipRollout.java", "bindings/java/examples/canary.svg", "bindings/java/examples/BigipArchive.java", "bindings/java/examples/BigipTmsh.java", "bindings/java/examples/BigipRest.java", "bindings/java/examples/BigipInspectRest.java", "bindings/java/examples/BigipRestTarget.java",
             "bindings/java/examples/BigipRuleTiming.java", "bindings/java/examples/BigipSampleTiming.java", "bindings/java/examples/BigipSampleConnections.java", "bindings/java/examples/BigipPoolMembers.java", "bindings/java/examples/BigipMonitorTiming.java", "bindings/java/examples/BigipVirtualConfiguration.java", "fixtures/profiler/rule-timing.json",
             "fixtures/archive-objects.scf"),
    "c": ("bindings/c/examples/estate_readers.c", "bindings/c/examples/estate-readers.svg",
            "bindings/c/examples/estate.c", "bindings/c/examples/estate.svg",
            "bindings/c/examples/rollout.c", "bindings/c/examples/canary.svg", "bindings/c/examples/archive.c", "bindings/c/examples/tmsh.c", "bindings/c/examples/rest.c", "bindings/c/examples/inspect_rest.c", "bindings/c/examples/rest_target.c", "fixtures/archive-objects.scf",
          "bindings/c/examples/rule_timing.c", "bindings/c/examples/sample_timing.c", "bindings/c/examples/sample_connections.c", "bindings/c/examples/pool_members.c", "bindings/c/examples/monitor_timing.c", "bindings/c/examples/virtual_configuration.c", "fixtures/profiler/rule-timing.json"),
    "cpp": ("bindings/cpp/examples/estate_readers.cpp", "bindings/cpp/examples/estate-readers.svg",
            "bindings/cpp/examples/estate.cpp", "bindings/cpp/examples/estate.svg",
            "bindings/cpp/examples/rollout.cpp", "bindings/cpp/examples/canary.svg", "bindings/cpp/examples/archive.cpp", "bindings/cpp/examples/tmsh.cpp", "bindings/cpp/examples/rest.cpp", "bindings/cpp/examples/inspect_rest.cpp", "bindings/cpp/examples/rest_target.cpp", "fixtures/archive-objects.scf",
            "bindings/cpp/examples/rule_timing.cpp", "bindings/cpp/examples/sample_timing.cpp", "bindings/cpp/examples/sample_connections.cpp", "bindings/cpp/examples/pool_members.cpp", "bindings/cpp/examples/monitor_timing.cpp", "bindings/cpp/examples/virtual_configuration.cpp", "fixtures/profiler/rule-timing.json"),
    "rust": ("crates/bigip-control/examples/inspect_rest.rs", "crates/bigip-control/examples/route_catalogue.rs",
             "crates/bigip-control/examples/destination.rs", "crates/bigip-control/examples/layers.rs",
             "crates/bigip-control/examples/archive_topology.rs", "crates/bigip-control/examples/tmsh_topology.rs",
             "crates/bigip-control/examples/rule_timing.rs", "fixtures/profiler/rule-timing.json",
             "crates/bigip-control/examples/sample_timing.rs",
             "crates/bigip-control/examples/sample_connections.rs",
             "crates/bigip-control/examples/pool_members.rs",
             "crates/bigip-control/examples/monitor_timing.rs",
             "crates/bigip-control/examples/virtual_configuration.rs",
             "crates/bigip-control/examples/objects.rs",
             "fixtures/archive-objects.scf"),
    "ruby": ("bindings/ruby/examples/endpoint.rb", "bindings/ruby/examples/monitor_policy.rb",
             "bindings/ruby/examples/estate.rb", "bindings/ruby/examples/estate.svg",
             "bindings/ruby/examples/rollout.rb", "bindings/ruby/examples/canary.svg", "bindings/ruby/examples/rest.rb", "bindings/ruby/examples/inspect_rest.rb", "bindings/ruby/examples/rest_target.rb",
             "bindings/ruby/examples/archive.rb", "bindings/ruby/examples/tmsh.rb",
             "bindings/ruby/examples/timing.rb", "fixtures/profiler/rule-timing.json",
             "bindings/ruby/examples/sample_timing.rb",
             "bindings/ruby/examples/sample_connections.rb",
             "bindings/ruby/examples/pool_members.rb",
             "bindings/ruby/examples/monitor_timing.rb",
             "bindings/ruby/examples/virtual_configuration.rb",
             "fixtures/archive-objects.scf"),
    "wasm": ("bindings/wasm/examples/estate.mjs", "bindings/wasm/examples/estate.html",
             "bindings/wasm/examples/estate.svg", "bindings/wasm/examples/canary.svg",
             "bindings/wasm/examples/endpoint.mjs", "bindings/wasm/examples/archive.mjs", "bindings/wasm/examples/archive.html",
             "bindings/wasm/examples/drivers.mjs", "bindings/wasm/examples/rest-target.mjs",
             "bindings/wasm/examples/timing.mjs", "fixtures/profiler/rule-timing.json",
             "fixtures/archive-objects.scf"),
    "javascript": ("bindings/js/examples/endpoint.mjs", "bindings/js/examples/monitor_policy.mjs",
                   "bindings/js/examples/estate.mjs", "bindings/js/examples/javascript-estate.svg",
                   "bindings/js/examples/rest.mjs", "bindings/js/examples/inspect_rest.mjs", "bindings/js/examples/rest_target.mjs", "bindings/js/examples/archive.mjs",
                   "bindings/js/examples/tmsh.mjs",
                   "bindings/js/examples/timing.mjs", "fixtures/profiler/rule-timing.json",
                   "bindings/js/examples/sample_timing.mjs",
                   "bindings/js/examples/sample_connections.mjs",
                   "bindings/js/examples/pool_members.mjs",
                   "bindings/js/examples/monitor_timing.mjs",
                   "bindings/js/examples/virtual_configuration.mjs",
                   "fixtures/archive-objects.scf"),
    "typescript": ("bindings/js/examples/endpoint.mts", "bindings/js/examples/monitor_policy.mts",
                   "bindings/js/examples/estate.mts", "bindings/js/examples/typescript-estate.svg",
                   "bindings/js/examples/rest.mts", "bindings/js/examples/inspect_rest.mts", "bindings/js/examples/rest_target.mts", "bindings/js/examples/archive.mts",
                   "bindings/js/examples/tmsh.mts",
                   "bindings/js/examples/timing.mts", "fixtures/profiler/rule-timing.json",
                   "bindings/js/examples/sample_timing.mts",
                   "bindings/js/examples/sample_connections.mts",
                   "bindings/js/examples/pool_members.mts",
                   "bindings/js/examples/monitor_timing.mts",
                   "bindings/js/examples/virtual_configuration.mts",
                   "fixtures/archive-objects.scf"),
    "tcl": ("bindings/tcl/examples/archive.tcl", "bindings/tcl/examples/rest_target.tcl", "fixtures/archive-objects.scf",
            "bindings/tcl/examples/timing.tcl", "fixtures/profiler/rule-timing.json",
            "bindings/tcl/examples/sample_timing.tcl",
            "bindings/tcl/examples/sample_connections.tcl",
            "bindings/tcl/examples/pool_members.tcl",
            "bindings/tcl/examples/monitor_timing.tcl",
            "bindings/tcl/examples/virtual_configuration.tcl",
            "bindings/tcl/examples/estate.tcl", "bindings/tcl/examples/plan.tcl",
            "bindings/tcl/examples/rollout.tcl", "bindings/tcl/examples/monitor_policy.tcl",
            "bindings/tcl/examples/estate.svg", "bindings/tcl/examples/canary.svg"),
    "go": ("bindings/go/examples/archive/main.go", "bindings/go/examples/rest-target/main.go", "fixtures/archive-objects.scf",
        "bindings/go/examples/timing/main.go", "fixtures/profiler/rule-timing.json",
        "bindings/go/examples/sample-timing/main.go",
        "bindings/go/examples/sample-connections/main.go",
        "bindings/go/examples/pool-members/main.go",
        "bindings/go/examples/monitor-timing/main.go",
        "bindings/go/examples/virtual-configuration/main.go",
        "bindings/go/examples/objects/main.go",
        "bindings/go/examples/estate/main.go", "bindings/go/examples/managed/main.go",
        "bindings/go/examples/monitor/main.go", "bindings/go/examples/go.mod", "bindings/go/examples/estate.svg", "bindings/go/examples/canary.svg",
        "bindings/go/go.mod",
        *(path.relative_to(ROOT).as_posix() for path in sorted((ROOT / "bindings/go").glob("*.go"))
          if not path.name.endswith("_test.go")),
    ),
    "python": ("bindings/python/examples/archive.py", "bindings/python/examples/rest_target.py", "fixtures/archive-objects.scf",
        "bindings/python/examples/timing.py", "fixtures/profiler/rule-timing.json",
        "bindings/python/examples/sample_timing.py",
        "bindings/python/examples/sample_connections.py",
        "bindings/python/examples/pool_members.py",
        "bindings/python/examples/monitor_timing.py",
        "bindings/python/examples/virtual_configuration.py",
        "bindings/python/examples/objects.py",
        "bindings/python/examples/estate.py", "bindings/python/examples/layers.py",
        "bindings/python/examples/observe.py", "bindings/python/examples/rollout.py",
        "bindings/python/examples/typed_deploy.py",
        "bindings/python/examples/monitor_policy.py",
        "bindings/python/examples/estate.svg", "bindings/python/examples/canary.svg",
        "fixtures/checkout.scf",
    ),
}
ESTATE_FIXTURES = tuple(f"fixtures/estate/{name}" for name in (
    "checkout.scf", "checkout-estate.json", "checkout-rehearsal.json", "checkout-two-site-release.json",
))
PAGE = """<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>{title}</title><link rel="stylesheet" href="{css}">
<body><nav><a href="{home}">BIG-IP control manuals</a></nav><main>{body}</main></body></html>
"""
CSS = """html {{ color-scheme: light dark; }} body {{ font: 1rem/1.6 system-ui, sans-serif;
margin: 2rem auto; padding: 0 1.25rem; max-width: 76rem; }}
nav {{ border-bottom: 1px solid GrayText; padding-bottom: .6rem; }}
pre {{ overflow: auto; tab-size: 4; padding: .8rem; background: color-mix(in srgb, CanvasText 9%, Canvas); }}
img {{ max-width: 100%; height: auto; }}
code {{ font-size: .9em; }} table {{ border-collapse: collapse; display: block; overflow: auto; }}
td, th {{ border: 1px solid GrayText; padding: .35rem .65rem; text-align: left; }}
""".replace("{{", "{").replace("}}", "}")
EXAMPLE = re.compile(r"^<!-- example: (source|rest|observe|tmsh) (\S+) -->$", re.MULTILINE)
SOURCE_LANGUAGES = {
    ".c": "c", ".cpp": "cpp", ".go": "go", ".java": "java", ".mjs": "javascript",
    ".html": "html", ".mts": "typescript", ".py": "python", ".rb": "ruby", ".rs": "rust", ".tcl": "tcl",
}
LINK = re.compile(r'\b(href|src)="([^"]+)"')


def relative(path, start):
    return Path(os.path.relpath(path, start)).as_posix()


def example_blocks(path, source):
    """Expand example directives into visible, copyable code blocks."""
    def expand(match):
        kind, target = match.groups()
        if kind == "source":
            script = (ROOT / target).resolve()
            if not script.is_relative_to(ROOT) or not script.is_file() or script.suffix not in SOURCE_LANGUAGES:
                raise ValueError(f"{path}: invalid example source {target}")
            language = SOURCE_LANGUAGES[script.suffix]
            program = script.read_text(encoding="utf-8")
        elif target not in REFERENCE_LANGUAGES:
            raise ValueError(f"{path}: unsupported example language {target}")
        else:
            language = target.lower()
            if kind == "rest":
                _, _, programs = render_rest_usage.example_programs(render_rest_usage.VIRTUAL, "GET")
            else:
                programs = render_tcl_reference.read_programs(
                    "virtual", "destination pool", ssh=kind == "tmsh",
                )
            program = programs[target]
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

    def stage_readme(guide, destination):
        def link(match):
            url = urlsplit(match[1])
            if url.scheme or url.netloc or not url.path:
                return match[0]
            resource = (guide.parent / unquote(url.path)).resolve()
            if resource in resources:
                target = SITE + quote(resources[resource].relative_to(out).as_posix())
            elif generated := generated_reference_target(resource, out):
                reference_targets.add(generated)
                target = SITE + quote(generated.relative_to(out).as_posix())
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
        native_wrapper_docs.build(out, readmes)

    for language in guides:
        directory, _ = native_wrapper_docs.NATIVE[language]
        for document in (out / directory).rglob("*.html"):
            def local_link(match):
                attr, raw = match.groups()
                if not raw.startswith(SITE):
                    return match[0]
                url = urlsplit(unescape(raw.removeprefix(SITE)))
                location = out / unquote(url.path)
                if url.path.startswith("typescript-api/") and not location.is_file():
                    raise ValueError(f"{document}: missing shared TypeScript reference {url.path}")
                target = relative(location, document.parent)
                if url.query:
                    target += "?" + url.query
                if url.fragment:
                    target += "#" + url.fragment
                return f'{attr}="{escape(target, quote=True)}"'

            source = document.read_text(encoding="utf-8")
            document.write_text(LINK.sub(local_link, source), encoding="utf-8")
    return reference_targets


def convert(path, destination, resources, ref, out):
    source = path.read_text(encoding="utf-8")
    html = subprocess.run(
        ["pandoc", "--preserve-tabs", "-f", "gfm", "-t", "html5"], input=example_blocks(path, source), text=True,
        check=True, stdout=subprocess.PIPE,
    ).stdout

    def link(match):
        attr, raw = match.groups()
        url = urlsplit(unescape(raw))
        if url.scheme or url.netloc or not url.path:
            return match.group()
        resource = (path.parent / unquote(url.path)).resolve()
        if resource in resources:
            target = relative(resources[resource], destination.parent)
        elif resource.is_relative_to(ROOT) and resource.exists():
            kind = "tree" if resource.is_dir() else "blob"
            target = f"https://github.com/bitwisecook/bigip-control-rs/{kind}/{ref}/{quote(resource.relative_to(ROOT).as_posix())}"
        elif resource.is_relative_to(ROOT) and resource.relative_to(ROOT).parts[0] in SITE_FOLDERS:
            target = relative(out / resource.relative_to(ROOT), destination.parent)
        else:
            return match.group()
        if url.query:
            target += "?" + url.query
        if url.fragment:
            target += "#" + url.fragment
        return f'{attr}="{escape(target, quote=True)}"'

    title = next((line[2:].strip() for line in source.splitlines() if line.startswith("# ")), path.stem)
    return escape(title), LINK.sub(link, html)


def check_coverage():
    exports = (ROOT / "crates/bigip-control/src/lib.rs").read_text()
    modules = set(re.findall(r"^pub use \w+ as (\w+);", exports, re.M))
    for names in re.findall(r"^pub use \w+::\{?([\w, \n]+)\}?;", exports, re.M):
        modules.update(re.findall(r"\w+", names))
    modules.remove("http")  # The http crate's own types.
    coverage = (ROOT / "bindings/coverage.md").read_text()
    documented = set(re.findall(r"^\| \[(\w+)\]\(", coverage, re.M))
    if modules != documented:
        raise SystemExit(f"Update the API coverage table for: {', '.join(sorted(modules ^ documented))}")

    protocol = (ROOT / "bindings/protocol/src/lib.rs").read_text()
    dispatch = protocol.split("match operation {", 1)[1].split('        _ =>', 1)[0]
    operations = {
        operation
        for line in re.findall(r'^        (".*?") =>', dispatch, re.M)
        for operation in re.findall(r'"(\w+)"', line)
    }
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
        examples = sources / "examples"
        examples.mkdir()
        for entry in EXAMPLE_FILES["python"]:
            source = ROOT / entry
            if source.suffix == ".py":
                shutil.copyfile(source, examples / source.name)
            elif source.suffix == ".svg":
                shutil.copyfile(out / entry, examples / source.name)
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
    html = re.sub(r'<pre class="doctools_example">(.*?)</pre>',
                  lambda match: highlighted_code("Tcl", unescape(match[1])), html, flags=re.DOTALL)
    html = html.replace("</head>", "<style>" + example_styles() + "</style></head>", 1)
    html = html.replace('<body><div class="doctools">', '<body><div class="doctools">'
                        '<p><a href="../index.html">All manuals</a> · '
                        '<a href="../bindings/tcl/docs/index.html">Tcl guide and catalogues</a></p>', 1)
    target.write_text(html, encoding="utf-8")
    for page in target.parent.glob("*.html"):
        if page == target:
            continue
        text = page.read_text(encoding="utf-8")
        text = re.sub(r'<dt>(<a name="\d+">(?:<b class="cmd">[^<]+</b> )?<b class="method">(\w+)</b>)',
                      r'<dt id="\2">\1', text)
        page.write_text(text, encoding="utf-8")


def build_go_manual(out):
    location = out / GO_MANUAL
    location.mkdir(parents=True, exist_ok=True)
    symbols = json.loads(subprocess.run(
        ["go", "run", str(ROOT / "tools/render-go-manual.go"), str(GO_SOURCE.parent)],
        check=True, stdout=subprocess.PIPE,
    ).stdout)

    def format_entry(entry):
        return entry["HTML"] + (highlighted_code("Go", entry["Declaration"]) if entry["Declaration"] else "")

    for name, page in symbols.items():
        entry = page["Entry"]
        title = escape(entry["Name"])
        body = f"<h1>{title}</h1>" + format_entry(entry)
        if name == "index":
            example = (ROOT / "bindings/go/examples/managed/main.go").read_text(encoding="utf-8")
            body += ('<p><a href="../bindings/go/docs/index.html">Go guide and catalogues</a></p>'
                     "<h2>Read a managed snapshot</h2>"
                     "<p>Run the script with an SCF and a qualified virtual server path.</p>"
                     + highlighted_code("Go", example))
            body += "<h2>Types</h2><ul>"
            body += "".join(f'<li><a href="{symbol}.html">{symbol}</a></li>'
                            for symbol in sorted(symbols) if symbol != "index") + "</ul>"
        else:
            body += '<p><a href="index.html">Go package index</a></p>'
        for member in page["Members"] or ():
            label = escape(member["Name"])
            body += f'<h2 id="{label}">{label}</h2>' + format_entry(member)
        (location / f"{name}.html").write_text(
            PAGE.format(title=title, body=body, css="../style.css", home="../index.html"), encoding="utf-8",
        )


def build(out, ref, rustdoc, python_docs, tcl_docs, go_docs, extra_docs=False, api_inventory=None):
    check_coverage()
    if not shutil.which("pandoc"):
        raise SystemExit("Install Pandoc to render the wrapper manuals (make docs)")
    out.mkdir(parents=True, exist_ok=True)
    sources = sorted(path for folder in MANUAL_FOLDERS for path in (ROOT / folder).rglob("*.md"))
    sources += [ROOT / "docs/build-wrappers.md", ROOT / "docs/native-tools.md"]
    pages = {p: out / p.relative_to(ROOT).with_suffix(".html") for p in sources}
    pages[ROOT / "bindings/README.md"] = out / "index.html"
    assets = {path: out / path.relative_to(ROOT)
              for folder in MANUAL_FOLDERS for path in (ROOT / folder).rglob("*.svg")}
    for entry in (*ESTATE_FIXTURES, *(entry for paths in EXAMPLE_FILES.values() for entry in paths)):
        if (ROOT / entry).is_file():
            assets[ROOT / entry] = out / entry
    for path, dest in assets.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest)
    resources = pages | assets | wrapper_scenarios.render(out)
    if python_docs:
        build_python_manual(out)
        resources[PYTHON_SOURCE / "index.rst"] = out / PYTHON_MANUAL / "index.html"
    else:
        resources[PYTHON_SOURCE / "index.rst"] = pages[ROOT / "bindings/python/docs/index.md"]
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
    (out / "style.css").write_text(CSS + pandoc_example_styles() + example_styles())
    (out / ".nojekyll").touch()
    for path, dest in pages.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        title, html = convert(path, dest, resources, ref, out)
        if python_docs and path == ROOT / "bindings/python/docs/index.md":
            html = html.replace("</h1>", f'</h1><p><a href="{relative(out / PYTHON_MANUAL / "index.html", dest.parent)}">'
                                'Python API reference and search (Sphinx)</a></p>', 1)
        if extra_docs:
            for language, (directory, entry) in native_wrapper_docs.NATIVE.items():
                if dest == out / MANUALS[language][0]:
                    href = relative(out / directory / entry, dest.parent)
                    html = html.replace("</h1>", f'</h1><p><a href="{href}">Native API reference</a></p>', 1)
                    if language == "wasm":
                        rust = relative(out / directory / "bigip_control_wasm/index.html", dest.parent)
                        html += f'<p><a href="{rust}">Rust WebAssembly exports</a></p>'
            if dest == out / "index.html":
                labels = {
                    "c": "C (Doxygen)", "cpp": "C++ (Doxygen)", "ruby": "Ruby (RDoc)",
                    "java": "Java (Javadoc)", "javascript": "JavaScript (JSDoc)",
                    "typescript": "TypeScript (TypeDoc)", "wasm": "WebAssembly browser binding (TypeDoc)",
                }
                html += "<h2>Native API references</h2><ul>"
                for language, (directory, entry) in native_wrapper_docs.NATIVE.items():
                    html += f'<li><a href="{directory}/{entry}">{labels[language]}</a></li>'
                html += "</ul>"
        if api_inventory and path == ROOT / "bindings/coverage.md":
            inventory = relative(out / "coverage/index.html", dest.parent)
            html = html.replace("</h1>", f'</h1><p><a href="{inventory}">Full API inventory</a></p>', 1)
        if rustdoc and dest == out / MANUALS["rust"][0]:
            api = relative(out / "rustdoc/bigip_control/index.html", dest.parent)
            html += f'<p><a href="{api}">Generated Rust API documentation</a></p>'
        dest.write_text(PAGE.format(title=title, body=html,
                                    css=relative(out / "style.css", dest.parent),
                                    home=relative(out / "index.html", dest.parent)))
    if rustdoc:
        cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
        shutil.copytree(cargo / "doc", out / "rustdoc", dirs_exist_ok=True, ignore=shutil.ignore_patterns("*.json"))
        # A package shown as a module of another one has no item list of its own.
        for page in (out / "rustdoc").glob("bigip_*/*/index.html"):
            if not (page.parent / "all.html").exists():
                text = page.read_text(encoding="utf-8")
                page.write_text(text.replace('href="all.html"', 'href="../all.html"'), encoding="utf-8")

    native_references = {
        "Rust": ("rustdoc", rustdoc), "Python": (PYTHON_MANUAL, python_docs),
        "Tcl": (TCL_MANUAL, tcl_docs), "Go": (GO_MANUAL, go_docs),
        **{language: (native_wrapper_docs.NATIVE[render_rest_usage.reference_slug(language)][0], extra_docs)
           for language in ("Ruby", "JavaScript", "TypeScript", "C", "C++", "Java")},
    }

    native_references[render_archive_reference.BROWSER] = (native_wrapper_docs.NATIVE["wasm"][0], extra_docs)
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
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(PAGE.format(title=escape(title), body=body,
                                        css=relative(out / "style.css", dest.parent),
                                        home=relative(out / "index.html", dest.parent)))

        if language != render_archive_reference.BROWSER:
            return render_tcl_reference.render(ROOT, language, reference_page)

        def browser_page(path, title, body, parent, api=None):
            reference_page(path, title,
                           f'<p><a href="{parent}">Reference index</a></p><h1>{escape(title)}</h1>{body}', api)

        render_archive_reference.render(ROOT, language, browser_page)
        return sum(1 for _ in location.rglob("*.html"))

    reference_count = sum(render_reference(language) for language in render_tcl_reference.REST_REFERENCE_LANGUAGES)
    reference_count += render_reference(render_archive_reference.BROWSER)
    for target in sorted(reference_targets):
        check_reference_target(target, "")
    print(f"Rendered {len(pages)} manual pages and {reference_count} language-specific management reference pages into {out}")


def build_inventory(out, rustdoc_json, rest_requests=None, rest_https_requests=(), *, ref="main"):
    data = wrapper_coverage.load_inventory(rustdoc_json, out, rest_requests, rest_https_requests)
    directory = out / "coverage"
    directory.mkdir(exist_ok=True)
    (directory / "inventory.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    totals = {}
    for value in data["items"].values():
        family = value["family"]
        totals[family] = totals.get(family, 0) + 1
    families = sorted(totals)
    body = ('<h1>Native wrapper coverage</h1>'
            '<p>Each language is measured against the same compiled API and catalogues. '
            'Recorded coverage requires a native reference, runnable example and a fixture test. '
            'Numbers count reviewed records in the register. Unrecorded items may already have bindings.</p>'
            '<p><a href="inventory.json">Download the complete inventory and coverage records</a></p>'
            '<h2>Inventory</h2><ul>')
    body += "".join(f"<li>{escape(name)} · {count}</li>" for name, count in sorted(totals.items()))
    body += "</ul><h2>Recorded language coverage</h2>"
    body += "<table><thead><tr><th>Language and runtime</th>"
    body += "".join(f"<th>{escape(family)}</th>" for family in families)
    body += "</tr></thead><tbody>"
    for language, runtime in data["languages"].items():
        summary = data["summary"][language]
        body += f'<tr><th scope="row">{escape(language)} ({escape(runtime)})</th>'
        for family in families:
            counts = summary[family]
            body += (f'<td>{counts["covered"]} covered<br>{counts["unavailable"]} unavailable'
                     f'<br>{counts["unrecorded"]} unrecorded</td>')
        body += "</tr>"
    body += "</tbody></table>"
    availability = Counter((item["family"], item["driver"]) for item in data["items"].values()
                           if "driver" in item)
    body += ("<h2>Driver availability</h2>"
             "<p>Inspection covers the REST exchange; typed response shapes are audited separately. "
             "Catalogue-only items have no generic invocation in this catalogue interface. "
             "Archive fields depend on the contents of the snapshot.</p>"
             "<table><thead><tr><th>Family</th><th>Driver support</th><th>Items</th></tr></thead><tbody>")
    for (family, driver), count in sorted(availability.items()):
        body += f"<tr><td>{escape(family)}</td><td>{escape(driver)}</td><td>{count}</td></tr>"
    body += ('</tbody></table><h2 id="unavailable-drivers">Unavailable drivers by language</h2>'
             '<p>Each language reports native coverage, documented unavailability and unrecorded items. '
             'Only unrecorded items block the completeness gate.</p>')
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
    if "rest_request_transport" in data:
        count = len(data["rest_request_transport"])
        body += (f'<h2 id="rest-request-transport">Scripted Rust REST requests</h2>'
                 f'<p>The offline transport checked {count} catalogue requests. The fixture verifies '
                 'HTTP methods, encoded paths and query strings, and preserves status, repeated headers '
                 'and body bytes in its synthetic response.</p>'
                 '<p><a href="../crates/bigip-control/docs/index.html#audit-catalogue-requests">Run the request audit</a></p>')
    if matrix := data.get("rest_https_matrix"):
        reports = data["rest_https_transport"]
        body += ('<h2 id="rest-https-transport">REST requests through loopback HTTPS</h2>'
                 '<p>The fixture exercises request encoding and HTTP data through a native SDK. '
                 'Managed object coverage has its own records above.</p>'
                 '<table><thead><tr><th>SDK</th><th>Runtime report</th><th>Status</th></tr></thead><tbody>')
        for runtime, result in matrix.items():
            status = f"{len(reports[runtime])} verified requests" if result["verified"] else "Report pending"
            body += (f'<tr><td>{escape(result["language"])}</td><td>{escape(runtime)}</td>'
                     f'<td>{status}</td></tr>')
        body += '</tbody></table>'
        supplemental = sorted(reports.keys() - matrix.keys())
        if supplemental:
            body += "<h3>Supplemental runs</h3><ul>"
            for runtime in supplemental:
                body += f"<li>{escape(runtime)} · {len(reports[runtime])} requests</li>"
            body += "</ul>"
        body += ('<p><a href="../bindings/coverage.html#catalogue-requests-over-https">'
                 'Run the HTTPS request audit</a></p>')

    def source_href(path):
        location = out / path
        if location.is_file():
            return "../" + quote(path)
        repo = "https://github.com/bitwisecook/bigip-control-rs"
        return f"{repo}/blob/{quote(ref, safe='')}/{quote(path)}"

    body += "<h2>Verified native references</h2>"
    body += ("<table><thead><tr><th>Language</th><th>Inventory item</th><th>Native member</th>"
             "<th>Example</th><th>Fixture test</th></tr></thead><tbody>")
    for language, records in data["covered"].items():
        for item, record in records.items():
            path = escape("../" + record["manual"], quote=True)
            example = escape(source_href(record["example"]), quote=True)
            test = escape(source_href(record["test"]), quote=True)
            body += (
                f"<tr><td>{escape(language)}</td><td><code>{escape(item)}</code></td>"
                f'<td><a href="{path}">{escape(record["symbol"])}</a></td>'
                f'<td><a href="{example}">Example source</a></td>'
                f'<td><a href="{test}">Fixture test</a></td></tr>'
            )
    body += "</tbody></table>"
    (directory / "index.html").write_text(
        PAGE.format(title="Native wrapper coverage", body=body, css="../style.css", home="../index.html"),
        encoding="utf-8",
    )
    index = out / "index.html"
    index.write_text(index.read_text().replace("</main>",
        '<p><a href="coverage/index.html">Full native wrapper coverage inventory</a></p></main>'))


def pack_manuals(site, out, python_docs, tcl_docs, go_docs, extra_docs=False):
    out.mkdir(parents=True, exist_ok=True)
    downloads = site / "downloads"
    downloads.mkdir(exist_ok=True)
    links = []
    for language, entries in MANUALS.items():
        native = {"python": (PYTHON_MANUAL, python_docs), "tcl": (TCL_MANUAL, tcl_docs), "go": (GO_MANUAL, go_docs)}
        directory, enabled = native.get(language, ("", False))
        if directory and not enabled:
            entries = tuple(entry for entry in entries if entry != directory)
        first = f"{directory}/index.html" if enabled else entries[0]
        if extra_docs and language in native_wrapper_docs.NATIVE:
            directory, index = native_wrapper_docs.NATIVE[language]
            entries = (*entries, directory)
            first = f"{directory}/{index}"
        paths = {site / "style.css"}
        examples = EXAMPLE_FILES.get(language, ())
        fixtures = ESTATE_FIXTURES if examples else ()
        for entry in (*entries, *examples, *fixtures, "docs/guides", "bindings/coverage.html", "coverage"):
            path = site / entry
            if path.is_dir():
                paths.update(p for p in path.rglob("*") if p.is_file())
            elif path.is_file():
                paths.add(path)
        filename = f"bigip-control-manuals-{language}-{VERSION}.zip"
        with zipfile.ZipFile(out / filename, "w", zipfile.ZIP_DEFLATED) as archive:
            document = PAGE.format(title=f"BIG-IP {language} manual",
                                   body=f'<p><a href="{first}">Open the {language} manual</a></p>',
                                   css="style.css", home=SITE)
            archive.writestr("index.html", document)
            for path in sorted(paths):
                name = path.relative_to(site).as_posix()
                if path.suffix != ".html":
                    archive.write(path, name)
                    continue

                def cross_manual_link(match):
                    attr, raw = match.groups()
                    url = urlsplit(unescape(raw))
                    if url.scheme or url.netloc or not url.path:
                        return match.group()
                    target = (path.parent / unquote(url.path)).resolve()
                    if not target.is_relative_to(site) or target in paths or target == site / "index.html":
                        return match.group()
                    absolute = SITE + quote(target.relative_to(site).as_posix())
                    if url.query:
                        absolute += "?" + url.query
                    if url.fragment:
                        absolute += "#" + url.fragment
                    return f'{attr}="{escape(absolute, quote=True)}"'

                archive.writestr(name, LINK.sub(cross_manual_link, path.read_text()))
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
