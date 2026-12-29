# SPDX-License-Identifier: MIT

"""Run the reference generator of each language for the published manuals."""

import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
BINDING = ROOT / "bindings"
NATIVE = {
    "c": ("c-family-api", "index.html"),
    "cpp": ("c-family-api", "cpp_binding.html"),
    "ruby": ("ruby-api", "index.html"),
    "java": ("java-api", "index.html"),
    # One reference for both languages, because the package has one set of types.
    "javascript": ("typescript-api", "index.html"),
    "typescript": ("typescript-api", "index.html"),
    "wasm": ("wasm-api", "index.html"),
}


def run(args, cwd, **options):
    subprocess.run(args, cwd=cwd, check=True, **options)


def node_docs(out, kind, readme):
    config = "wasm-typedoc.json" if kind == "wasm" else "typedoc.json"
    args = ["typedoc", "--options", config, "--readme", str(readme), "--out", str(out)]
    packages = ["typedoc@0.28.20", "typescript@6.0.3"]
    tools = os.environ.get("BIGIP_NODE_DOC_BIN")
    command = [str(Path(tools) / args[0]), *args[1:]] if tools else [
        "npm", "exec", "--yes", *(f"--package={package}" for package in packages), "--", *args,
    ]
    run(command, BINDING / "js")


def declare_colour_schemes(directory, palette=None, *, decorate=None):
    """Advertise native palettes and attach any generator-specific stylesheet."""
    overlay = directory / "manual-native-dark.css"
    if palette:
        shutil.copyfile(ROOT / "tools/doc-styles" / palette, overlay)
    for page in directory.rglob("*.html"):
        source = page.read_text(encoding="utf-8")
        themed = source
        if 'name="color-scheme"' not in themed:
            themed = re.sub(
                r"<head(?:\s[^>]*)?>", r'\g<0>\n<meta name="color-scheme" content="light dark">',
                themed, count=1, flags=re.IGNORECASE,
            )
        if palette and overlay.name not in themed:
            href = Path(os.path.relpath(overlay, page.parent)).as_posix()
            themed = re.sub(
                r"(?=</head>|<body(?:\s|>))", f'<link rel="stylesheet" href="{href}">\n',
                themed, count=1, flags=re.IGNORECASE,
            )
        if decorate is not None:
            themed = decorate(themed)
        if themed != source:
            page.write_text(themed, encoding="utf-8")


def build(out, node_readmes, *, decorate=None):
    def target(kind):
        return out / NATIVE[kind][0]
    with TemporaryDirectory(prefix="bigip-doxygen-") as directory:
        config = Path(directory) / "Doxyfile"
        config.write_text(
            (BINDING / "c/Doxyfile").read_text() + f'\nOUTPUT_DIRECTORY = "{target("c")}"\nHTML_OUTPUT = .\n',
            encoding="utf-8",
        )
        run(["doxygen", str(config)], BINDING)

    run(["rdoc", "--quiet", "-i", "examples", "--main", "README.rdoc", "--op", str(target("ruby")), "README.rdoc", "lib"],
        BINDING / "ruby")
    java = BINDING / "java"
    sources = sorted(str(path) for path in (java / "src").rglob("*.java"))
    run(["javadoc", "-quiet", "--snippet-path", str(java / "examples"),
         "-d", str(target("java")), *sources], java)
    if not (BINDING / "js/node_modules/@types/node").is_dir():
        run(["npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"], BINDING / "js")
    for kind in ("typescript", "wasm"):
        node_docs(target(kind), kind, node_readmes[kind])

    cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    shutil.copytree(cargo / "wasm32-unknown-unknown/doc", target("wasm"), dirs_exist_ok=True)
    for directory, index in NATIVE.values():
        if not (out / directory / index).is_file():
            raise SystemExit(f"missing native reference: {directory}/{index}")

    palettes = {"java-api": "javadoc-dark.css", "ruby-api": "rdoc-dark.css"}
    for directory in sorted({directory for directory, _ in NATIVE.values()}):
        declare_colour_schemes(out / directory, palettes.get(directory), decorate=decorate)
