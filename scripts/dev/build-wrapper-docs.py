#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render the existing language manuals into a portable GitHub Pages site."""

import argparse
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
import render_rest_usage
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
REFERENCE_LANGUAGES = ("Tcl", "Go", "Python")
MANUALS = {
    "rust": ("wrapper/rendered/rust.html", "wrapper/rendered/rust-api", "rustdoc"),
    "python": ("wrapper/rendered/python.html", "wrapper/rendered/python", "wrapper/rendered/python-reference", PYTHON_MANUAL),
    "go": ("wrapper/rendered/go.html", "wrapper/rendered/go", "wrapper/rendered/go-reference", GO_MANUAL),
    "c": ("wrapper/rendered/c.html", "wrapper/rendered/c"),
    "cpp": ("wrapper/rendered/cpp.html", "wrapper/rendered/cpp"),
    "tcl": ("wrapper/rendered/tcl.html", "wrapper/rendered/tcl-reference", TCL_MANUAL),
    "ruby": ("wrapper/rendered/ruby.html", "wrapper/rendered/ruby"),
    "java": ("wrapper/rendered/java.html", "wrapper/rendered/java"),
    "javascript": ("wrapper/js/README.html", "wrapper/rendered/javascript"),
    "typescript": ("wrapper/js/typescript.html", "wrapper/rendered/typescript"),
    "wasm": ("wrapper/wasm/README.html", "wrapper/rendered/wasm"),
}
EXAMPLE_FILES = {
    "tcl": ("wrapper/examples/tcl_estate.tcl", "wrapper/examples/tcl_plan.tcl",
            "wrapper/examples/tcl_rollout.tcl"),
    "go": (
        "wrapper/examples/go/estate/main.go", "wrapper/examples/go/managed/main.go", "wrapper/examples/go/go.mod",
        "wrapper/go/go.mod",
        *(path.relative_to(ROOT).as_posix() for path in sorted((ROOT / "wrapper/go").glob("*.go"))
          if not path.name.endswith("_test.go")),
    ),
    "python": (
        "wrapper/examples/python_estate.py", "wrapper/examples/python_layers.py",
        "wrapper/examples/python_observe.py", "wrapper/examples/python_rollout.py",
        "wrapper/examples/python_typed_deploy.py",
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
    ".mts": "typescript", ".py": "python", ".rb": "ruby", ".rs": "rust", ".tcl": "tcl",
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
        text = re.sub(r'<dt>(<a name="\d+"><b class="method">(\w+)</b>)',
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


def build(out, ref, rustdoc, python_docs, tcl_docs, go_docs):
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
        assets[ROOT / entry] = out / entry
    for path, dest in assets.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest)
    resources = pages | assets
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
    (out / "style.css").write_text(CSS + pandoc_example_styles() + example_styles())
    (out / ".nojekyll").touch()
    for path, dest in pages.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        title, html = convert(path, dest, resources, ref)
        if python_docs and path == ROOT / "wrapper/rendered/python.md":
            html = html.replace("</h1>", '</h1><p><a href="../../python-api/index.html">'
                                'Python API reference and search (Sphinx)</a></p>', 1)
        if rustdoc and path.name == "rust.md":
            html += '<p><a href="../../rustdoc/tcl_bigip_rest/index.html">Generated Rust API documentation</a></p>'
        dest.write_text(PAGE.format(title=title, body=html,
                                    css=relative(out / "style.css", dest.parent),
                                    home=relative(out / "index.html", dest.parent)))
    def render_reference(language):
        location = out / f"wrapper/rendered/{language.lower()}-reference"

        def reference_page(path, title, body, api=None):
            dest = location / path
            if api and {"Python": python_docs, "Tcl": tcl_docs, "Go": go_docs}[language]:
                label, symbol, member = api
                if language == "Python":
                    target = out / PYTHON_MANUAL / "api" / f"{symbol}.html"
                    anchor = f"{symbol}.{member}" if member else ""
                else:
                    target = out / (TCL_MANUAL if language == "Tcl" else GO_MANUAL) / f"{symbol}.html"
                    anchor = member
                check_reference_target(target, anchor)
                fragment = f"#{anchor}" if anchor else ""
                body += f'<p><a href="{relative(target, dest.parent)}{fragment}">{escape(label)}</a></p>'
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(PAGE.format(title=escape(title), body=body,
                                        css=relative(out / "style.css", dest.parent),
                                        home=relative(out / "index.html", dest.parent)))

        return render_tcl_reference.render(ROOT, language, reference_page)

    reference_count = sum(render_reference(language) for language in REFERENCE_LANGUAGES)
    if rustdoc:
        cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
        shutil.copytree(cargo / "doc", out / "rustdoc", dirs_exist_ok=True)
    print(f"Rendered {len(pages)} manual pages and {reference_count} language-specific management reference pages into {out}")


def pack_manuals(site, out, python_docs, tcl_docs, go_docs):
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
        paths = {site / "style.css"}
        examples = EXAMPLE_FILES.get(language, ())
        fixtures = ESTATE_FIXTURES if examples else ()
        for entry in (*entries, *examples, *fixtures, "wrapper/layers", "wrapper/rendered/coverage.html"):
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
    args = parser.parse_args()
    build(args.out.resolve(), args.ref, args.rustdoc, args.python_docs, args.tcl_docs, args.go_docs)
    if args.packs:
        pack_manuals(args.out.resolve(), args.packs.resolve(), args.python_docs, args.tcl_docs, args.go_docs)
