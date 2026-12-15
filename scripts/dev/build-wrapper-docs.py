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

ROOT = Path(__file__).resolve().parents[2]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
SITE = "https://bitwisecook.github.io/bigip-control-rs/"
PYTHON_SOURCE = ROOT / "wrapper/python/docs"
PYTHON_MANUAL = "python-api"
TCL_SOURCE = ROOT / "wrapper/tcl/bigip.man"
TCL_MANUAL = "tcl-api"
GO_SOURCE = ROOT / "wrapper/go/doc.go"
GO_MANUAL = "go-api"
REFERENCE_LANGUAGES = render_tcl_reference.MANAGED_REFERENCE_LANGUAGES
MANUALS = {
    "rust": ("wrapper/rendered/rust.html", "wrapper/rendered/rust-api", "wrapper/rendered/rust-reference", "rustdoc"),
    "python": ("wrapper/rendered/python.html", "wrapper/rendered/python", "wrapper/rendered/python-reference", PYTHON_MANUAL),
    "go": ("wrapper/rendered/go.html", "wrapper/rendered/go", "wrapper/rendered/go-reference", GO_MANUAL),
    "c": ("wrapper/rendered/c.html", "wrapper/rendered/c", "wrapper/rendered/c-reference"),
    "cpp": ("wrapper/rendered/cpp.html", "wrapper/rendered/cpp", "wrapper/rendered/cpp-reference"),
    "tcl": ("wrapper/rendered/tcl.html", "wrapper/rendered/tcl-reference", TCL_MANUAL),
    "ruby": ("wrapper/rendered/ruby.html", "wrapper/rendered/ruby", "wrapper/rendered/ruby-reference"),
    "java": ("wrapper/rendered/java.html", "wrapper/rendered/java", "wrapper/rendered/java-reference"),
    "javascript": ("wrapper/js/README.html", "wrapper/rendered/javascript", "wrapper/rendered/javascript-reference", "wrapper/js/index.mjs",
                   "wrapper/js/management.mjs"),
    "typescript": ("wrapper/js/typescript.html", "wrapper/rendered/typescript", "wrapper/rendered/typescript-reference", "wrapper/js/index.mjs",
                   "wrapper/js/management.mjs", "wrapper/js/index.d.mts", "wrapper/js/management.d.mts"),
    "wasm": ("wrapper/wasm/README.html", "wrapper/rendered/wasm", "wrapper/rendered/wasm-reference"),
}
EXAMPLE_FILES = {
    "java": ("wrapper/examples/BigipEstateReaders.java", "wrapper/examples/java-estate-readers.svg",
             "wrapper/examples/BigipEstate.java", "wrapper/examples/java-estate.svg", "wrapper/examples/BigipRollout.java", "wrapper/examples/java-canary.svg", "wrapper/examples/BigipArchive.java", "wrapper/examples/BigipTmsh.java", "wrapper/examples/BigipRest.java", "wrapper/examples/BigipInspectRest.java", "wrapper/examples/BigipRestTarget.java",
             "wrapper/examples/BigipRuleTiming.java", "wrapper/examples/BigipSampleTiming.java", "wrapper/examples/BigipSampleConnections.java", "wrapper/examples/BigipPoolMembers.java", "wrapper/examples/BigipMonitorTiming.java", "wrapper/examples/BigipVirtualConfiguration.java", "wrapper/examples/rule-timing.json",
             "wrapper/examples/archive-objects.scf"),
    "c": ("wrapper/examples/c_estate_readers.c", "wrapper/examples/c-estate-readers.svg",
            "wrapper/examples/c_estate.c", "wrapper/examples/c-estate.svg",
            "wrapper/examples/c_rollout.c", "wrapper/examples/c-canary.svg", "wrapper/examples/c_archive.c", "wrapper/examples/c_tmsh.c", "wrapper/examples/c_rest.c", "wrapper/examples/c_inspect_rest.c", "wrapper/examples/c_rest_target.c", "wrapper/examples/archive-objects.scf",
          "wrapper/examples/c_rule_timing.c", "wrapper/examples/c_sample_timing.c", "wrapper/examples/c_sample_connections.c", "wrapper/examples/c_pool_members.c", "wrapper/examples/c_monitor_timing.c", "wrapper/examples/c_virtual_configuration.c", "wrapper/examples/rule-timing.json"),
    "cpp": ("wrapper/examples/cpp_estate_readers.cpp", "wrapper/examples/cpp-estate-readers.svg",
            "wrapper/examples/cpp_estate.cpp", "wrapper/examples/cpp-estate.svg",
            "wrapper/examples/cpp_rollout.cpp", "wrapper/examples/cpp-canary.svg", "wrapper/examples/cpp_archive.cpp", "wrapper/examples/cpp_tmsh.cpp", "wrapper/examples/cpp_rest.cpp", "wrapper/examples/cpp_inspect_rest.cpp", "wrapper/examples/cpp_rest_target.cpp", "wrapper/examples/archive-objects.scf",
            "wrapper/examples/cpp_rule_timing.cpp", "wrapper/examples/cpp_sample_timing.cpp", "wrapper/examples/cpp_sample_connections.cpp", "wrapper/examples/cpp_pool_members.cpp", "wrapper/examples/cpp_monitor_timing.cpp", "wrapper/examples/cpp_virtual_configuration.cpp", "wrapper/examples/rule-timing.json"),
    "rust": ("rust/tcl-bigip-rest/examples/inspect_rest.rs", "rust/tcl-bigip-rest/examples/route_catalogue.rs",
             "rust/tcl-bigip-rest/examples/destination.rs", "rust/tcl-bigip-rest/examples/layers.rs",
             "rust/tcl-bigip-rest/examples/archive_topology.rs", "rust/tcl-bigip-rest/examples/tmsh_topology.rs",
             "rust/tcl-bigip-rest/examples/rule_timing.rs", "wrapper/examples/rule-timing.json",
             "rust/tcl-bigip-rest/examples/sample_timing.rs",
             "rust/tcl-bigip-rest/examples/sample_connections.rs",
             "rust/tcl-bigip-rest/examples/pool_members.rs",
             "rust/tcl-bigip-rest/examples/monitor_timing.rs",
             "rust/tcl-bigip-rest/examples/virtual_configuration.rs",
             "rust/tcl-bigip-rest/examples/objects.rs",
             "wrapper/examples/archive-objects.scf"),
    "ruby": ("wrapper/examples/ruby_endpoint.rb", "wrapper/examples/ruby_monitor_policy.rb",
             "wrapper/examples/ruby_estate.rb", "wrapper/examples/ruby-estate.svg",
             "wrapper/examples/ruby_rollout.rb", "wrapper/examples/ruby-canary.svg", "wrapper/examples/ruby_rest.rb", "wrapper/examples/ruby_inspect_rest.rb", "wrapper/examples/ruby_rest_target.rb",
             "wrapper/examples/ruby_archive.rb", "wrapper/examples/ruby_tmsh.rb",
             "wrapper/examples/ruby_timing.rb", "wrapper/examples/rule-timing.json",
             "wrapper/examples/ruby_sample_timing.rb",
             "wrapper/examples/ruby_sample_connections.rb",
             "wrapper/examples/ruby_pool_members.rb",
             "wrapper/examples/ruby_monitor_timing.rb",
             "wrapper/examples/ruby_virtual_configuration.rb",
             "wrapper/examples/archive-objects.scf"),
    "wasm": ("wrapper/examples/wasm/estate.mjs", "wrapper/examples/wasm/estate.html",
             "wrapper/examples/wasm-estate.svg", "wrapper/examples/wasm-canary.svg",
             "wrapper/examples/wasm/endpoint.mjs", "wrapper/examples/wasm/archive.mjs", "wrapper/examples/wasm/archive.html",
             "wrapper/examples/wasm/drivers.mjs", "wrapper/examples/wasm/rest-target.mjs",
             "wrapper/examples/wasm/timing.mjs", "wrapper/examples/rule-timing.json",
             "wrapper/examples/archive-objects.scf"),
    "javascript": ("wrapper/examples/javascript_endpoint.mjs", "wrapper/examples/javascript_monitor_policy.mjs",
                   "wrapper/examples/javascript_estate.mjs", "wrapper/examples/javascript-estate.svg",
                   "wrapper/examples/javascript_rest.mjs", "wrapper/examples/javascript_inspect_rest.mjs", "wrapper/examples/javascript_rest_target.mjs", "wrapper/examples/javascript_archive.mjs",
                   "wrapper/examples/javascript_tmsh.mjs",
                   "wrapper/examples/javascript_timing.mjs", "wrapper/examples/rule-timing.json",
                   "wrapper/examples/javascript_sample_timing.mjs",
                   "wrapper/examples/javascript_sample_connections.mjs",
                   "wrapper/examples/javascript_pool_members.mjs",
                   "wrapper/examples/javascript_monitor_timing.mjs",
                   "wrapper/examples/javascript_virtual_configuration.mjs",
                   "wrapper/examples/archive-objects.scf"),
    "typescript": ("wrapper/examples/typescript_endpoint.mts", "wrapper/examples/typescript_monitor_policy.mts",
                   "wrapper/examples/typescript_estate.mts", "wrapper/examples/typescript-estate.svg",
                   "wrapper/examples/typescript_rest.mts", "wrapper/examples/typescript_inspect_rest.mts", "wrapper/examples/typescript_rest_target.mts", "wrapper/examples/typescript_archive.mts",
                   "wrapper/examples/typescript_tmsh.mts",
                   "wrapper/examples/typescript_timing.mts", "wrapper/examples/rule-timing.json",
                   "wrapper/examples/typescript_sample_timing.mts",
                   "wrapper/examples/typescript_sample_connections.mts",
                   "wrapper/examples/typescript_pool_members.mts",
                   "wrapper/examples/typescript_monitor_timing.mts",
                   "wrapper/examples/typescript_virtual_configuration.mts",
                   "wrapper/examples/archive-objects.scf"),
    "tcl": ("wrapper/examples/tcl_archive.tcl", "wrapper/examples/tcl_rest_target.tcl", "wrapper/examples/archive-objects.scf",
            "wrapper/examples/tcl_timing.tcl", "wrapper/examples/rule-timing.json",
            "wrapper/examples/tcl_sample_timing.tcl",
            "wrapper/examples/tcl_sample_connections.tcl",
            "wrapper/examples/tcl_pool_members.tcl",
            "wrapper/examples/tcl_monitor_timing.tcl",
            "wrapper/examples/tcl_virtual_configuration.tcl",
            "wrapper/examples/tcl_estate.tcl", "wrapper/examples/tcl_plan.tcl",
            "wrapper/examples/tcl_rollout.tcl", "wrapper/examples/tcl_monitor_policy.tcl",
            "wrapper/examples/tcl-estate.svg", "wrapper/examples/tcl-canary.svg"),
    "go": ("wrapper/examples/go/archive/main.go", "wrapper/examples/go/rest-target/main.go", "wrapper/examples/archive-objects.scf",
        "wrapper/examples/go/timing/main.go", "wrapper/examples/rule-timing.json",
        "wrapper/examples/go/sample-timing/main.go",
        "wrapper/examples/go/sample-connections/main.go",
        "wrapper/examples/go/pool-members/main.go",
        "wrapper/examples/go/monitor-timing/main.go",
        "wrapper/examples/go/virtual-configuration/main.go",
        "wrapper/examples/go/objects/main.go",
        "wrapper/examples/go/estate/main.go", "wrapper/examples/go/managed/main.go",
        "wrapper/examples/go/monitor/main.go", "wrapper/examples/go/go.mod", "wrapper/examples/go-estate.svg", "wrapper/examples/go-canary.svg",
        "wrapper/go/go.mod",
        *(path.relative_to(ROOT).as_posix() for path in sorted((ROOT / "wrapper/go").glob("*.go"))
          if not path.name.endswith("_test.go")),
    ),
    "python": ("wrapper/examples/python_archive.py", "wrapper/examples/python_rest_target.py", "wrapper/examples/archive-objects.scf",
        "wrapper/examples/python_timing.py", "wrapper/examples/rule-timing.json",
        "wrapper/examples/python_sample_timing.py",
        "wrapper/examples/python_sample_connections.py",
        "wrapper/examples/python_pool_members.py",
        "wrapper/examples/python_monitor_timing.py",
        "wrapper/examples/python_virtual_configuration.py",
        "wrapper/examples/python_objects.py",
        "wrapper/examples/python_estate.py", "wrapper/examples/python_layers.py",
        "wrapper/examples/python_observe.py", "wrapper/examples/python_rollout.py",
        "wrapper/examples/python_typed_deploy.py",
        "wrapper/examples/python_monitor_policy.py",
        "wrapper/examples/python-estate.svg", "wrapper/examples/python-canary.svg",
        "wrapper/examples/checkout.scf",
    ),
}
ESTATE_FIXTURES = tuple(f"docs/design/f5/examples/{name}" for name in (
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
    rendered = ROOT / "wrapper/rendered"
    if resource.suffix != ".html" or not resource.is_relative_to(rendered):
        return None
    language, *parts = resource.relative_to(rendered).parts
    if parts and language.endswith("-reference") and language.removesuffix("-reference") in MANUALS:
        return out / resource.relative_to(ROOT)
    return None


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
            "javascript": ROOT / "wrapper/js/README.md",
            "typescript": ROOT / "wrapper/js/typescript.md",
            "wasm": ROOT / "wrapper/wasm/README.md",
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


def convert(path, destination, resources, ref):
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
    crate = ROOT / "rust/tcl-bigip-rest/src"
    modules = set(re.findall(r"^pub mod (\w+);", (crate / "lib.rs").read_text(), re.M))
    coverage = (ROOT / "wrapper/rendered/coverage.md").read_text()
    documented = set(re.findall(r"^\| \[(\w+)\]\(../../rust/tcl-bigip-rest/src/\w+\.rs\)", coverage, re.M))
    if modules != documented:
        raise SystemExit(f"Update the API coverage table for: {', '.join(sorted(modules ^ documented))}")

    bindings = (crate / "bindings.rs").read_text()
    dispatch = bindings.split("match operation {", 1)[1].split('        _ =>', 1)[0]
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
        [os.environ.get("BIGIP_TCLSH", "tclsh"), str(ROOT / "scripts/dev/render-tcl-manual.tcl"),
         str(TCL_SOURCE), str(target.parent)],
        check=True,
    )
    html = target.read_text(encoding="utf-8")
    html = re.sub(r'<pre class="doctools_example">(.*?)</pre>',
                  lambda match: highlighted_code("Tcl", unescape(match[1])), html, flags=re.DOTALL)
    html = html.replace("</head>", "<style>" + example_styles() + "</style></head>", 1)
    html = html.replace('<body><div class="doctools">', '<body><div class="doctools">'
                        '<p><a href="../index.html">All manuals</a> · '
                        '<a href="../wrapper/rendered/tcl.html">Tcl guide and catalogues</a></p>', 1)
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
        ["go", "run", str(ROOT / "scripts/dev/render-go-manual.go"), str(GO_SOURCE.parent)],
        check=True, stdout=subprocess.PIPE,
    ).stdout)

    def format_entry(entry):
        return entry["HTML"] + (highlighted_code("Go", entry["Declaration"]) if entry["Declaration"] else "")

    for name, page in symbols.items():
        entry = page["Entry"]
        title = escape(entry["Name"])
        body = f"<h1>{title}</h1>" + format_entry(entry)
        if name == "index":
            example = (ROOT / "wrapper/examples/go/managed/main.go").read_text(encoding="utf-8")
            body += ('<p><a href="../wrapper/rendered/go.html">Go guide and catalogues</a></p>'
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
    sources = sorted((ROOT / "wrapper").rglob("*.md"))
    sources += [ROOT / "docs/build-wrappers.md"]
    pages = {p: out / p.relative_to(ROOT).with_suffix(".html") for p in sources}
    pages[ROOT / "wrapper/README.md"] = out / "index.html"
    assets = {path: out / path.relative_to(ROOT) for path in (ROOT / "wrapper").rglob("*.svg")}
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
        resources[PYTHON_SOURCE / "index.rst"] = pages[ROOT / "wrapper/rendered/python.md"]
    if tcl_docs:
        build_tcl_manual(out)
        resources[TCL_SOURCE] = out / TCL_MANUAL / "index.html"
    else:
        resources[TCL_SOURCE] = pages[ROOT / "wrapper/rendered/tcl.md"]
    if go_docs:
        build_go_manual(out)
        resources[GO_SOURCE] = out / GO_MANUAL / "index.html"
    else:
        resources[GO_SOURCE] = pages[ROOT / "wrapper/rendered/go.md"]
    reference_targets = build_extra_native_manuals(out, resources, ref) if extra_docs else ()
    (out / "style.css").write_text(CSS + pandoc_example_styles() + example_styles())
    (out / ".nojekyll").touch()
    for path, dest in pages.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        title, html = convert(path, dest, resources, ref)
        if python_docs and path == ROOT / "wrapper/rendered/python.md":
            html = html.replace("</h1>", '</h1><p><a href="../../python-api/index.html">'
                                'Python API reference and search (Sphinx)</a></p>', 1)
        if extra_docs:
            for language, (directory, entry) in native_wrapper_docs.NATIVE.items():
                if dest == out / MANUALS[language][0]:
                    href = relative(out / directory / entry, dest.parent)
                    html = html.replace("</h1>", f'</h1><p><a href="{href}">Native API reference</a></p>', 1)
                    if language == "wasm":
                        rust = relative(out / directory / "tcl_bigip_bindings_wasm/index.html", dest.parent)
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
        if api_inventory and path == ROOT / "wrapper/rendered/coverage.md":
            html = html.replace("</h1>", '</h1><p><a href="../../coverage/index.html">Full API inventory</a></p>', 1)
        if rustdoc and path.name == "rust.md":
            html += '<p><a href="../../rustdoc/tcl_bigip_rest/index.html">Generated Rust API documentation</a></p>'
        dest.write_text(PAGE.format(title=title, body=html,
                                    css=relative(out / "style.css", dest.parent),
                                    home=relative(out / "index.html", dest.parent)))
    if rustdoc:
        cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
        shutil.copytree(cargo / "doc", out / "rustdoc", dirs_exist_ok=True, ignore=shutil.ignore_patterns("*.json"))

    native_references = {
        "Rust": ("rustdoc", rustdoc), "Python": (PYTHON_MANUAL, python_docs),
        "Tcl": (TCL_MANUAL, tcl_docs), "Go": (GO_MANUAL, go_docs),
        **{language: (native_wrapper_docs.NATIVE[render_rest_usage.reference_slug(language)][0], extra_docs)
           for language in ("Ruby", "JavaScript", "TypeScript", "C", "C++", "Java")},
    }

    native_references[render_archive_reference.BROWSER] = (native_wrapper_docs.NATIVE["wasm"][0], extra_docs)
    verify_native_target = cache(check_reference_target)

    def render_reference(language):
        location = out / f"wrapper/rendered/{render_archive_reference.language_slug(language)}-reference"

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
                 '<p><a href="../wrapper/rendered/rust.html#audit-catalogue-requests">Run the request audit</a></p>')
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
        body += ('<p><a href="../wrapper/rendered/coverage.html#catalogue-requests-over-https">'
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
        for entry in (*entries, *examples, *fixtures, "wrapper/layers", "wrapper/rendered/coverage.html", "coverage"):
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
