# SPDX-License-Identifier: MIT

"""Invoke each language's reference generator for the published SDK manuals."""

import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
WRAPPER = ROOT / "wrapper"
NATIVE = {
    "c": ("c-family-api", "index.html"),
    "cpp": ("c-family-api", "cpp_binding.html"),
    "ruby": ("ruby-api", "index.html"),
    "java": ("java-api", "index.html"),
    "javascript": ("javascript-api", "index.html"),
    "typescript": ("typescript-api", "index.html"),
    "wasm": ("wasm-api", "index.html"),
}


def run(args, cwd, **options):
    subprocess.run(args, cwd=cwd, check=True, **options)


def node_docs(out, kind, readme):
    source = WRAPPER / "js"
    if kind == "javascript":
        args = ["jsdoc", "-c", "jsdoc.json", "-R", str(readme), "-d", str(out), "index.mjs", "management.mjs"]
        packages = ["jsdoc@4.0.4"]
    else:
        config = "wasm-typedoc.json" if kind == "wasm" else "typedoc.json"
        args = ["typedoc", "--options", config, "--readme", str(readme), "--out", str(out)]
        packages = ["typedoc@0.28.15", "typescript@5.9.3"]
    tools = os.environ.get("BIGIP_NODE_DOC_BIN")
    command = [str(Path(tools) / args[0]), *args[1:]] if tools else [
        "npm", "exec", "--yes", *(f"--package={package}" for package in packages), "--", *args,
    ]
    run(command, source)


def build(out, node_readmes):
    def target(kind):
        return out / NATIVE[kind][0]
    with TemporaryDirectory(prefix="bigip-doxygen-") as directory:
        config = Path(directory) / "Doxyfile"
        config.write_text(
            (WRAPPER / "c/Doxyfile").read_text() + f'\nOUTPUT_DIRECTORY = "{target("c")}"\nHTML_OUTPUT = .\n',
            encoding="utf-8",
        )
        run(["doxygen", str(config)], WRAPPER)

    run(["rdoc", "--quiet", "-i", "../examples", "--main", "README.rdoc", "--op", str(target("ruby")), "README.rdoc", "lib"],
        WRAPPER / "ruby")
    java = WRAPPER / "java"
    sources = sorted(str(path) for path in (java / "src").rglob("*.java"))
    run(["javadoc", "-quiet", "--snippet-path", str(WRAPPER / "examples"),
         "-d", str(target("java")), *sources], java)
    for kind in ("javascript", "typescript", "wasm"):
        node_docs(target(kind), kind, node_readmes[kind])

    cargo = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    shutil.copytree(cargo / "wasm32-unknown-unknown/doc", target("wasm"), dirs_exist_ok=True)
    for directory, index in NATIVE.values():
        if not (out / directory / index).is_file():
            raise SystemExit(f"missing native reference: {directory}/{index}")
