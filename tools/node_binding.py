# SPDX-License-Identifier: MIT

"""Build the Node.js binding: the Node-API module for this platform, and the compiled TypeScript in dist."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
BINDING = ROOT / "bindings/js"


def build(library, output, *extra):
    """Put the module in OUTPUT/PLATFORM-ARCH. It operates with each version of Node.js from 22."""
    prefix, platform = subprocess.check_output(
        ["node", "-p", "`${process.config.variables.node_prefix}\\n${process.platform}-${process.arch}`"],
        text=True).splitlines()
    places = [os.environ.get("BIGIP_NODE_HEADERS"), Path(prefix) / "include/node",
              Path(shutil.which("node")).resolve().parents[1] / "include/node"]
    headers = next((path for path in places if path and (Path(path) / "node_api.h").is_file()), None)
    if headers is None:
        raise SystemExit("Set BIGIP_NODE_HEADERS to the folder that has node_api.h")
    folder = Path(output) / platform
    folder.mkdir(parents=True, exist_ok=True)
    module = folder / "bigip.node"
    if sys.platform == "darwin":
        flags = ["-bundle", "-undefined", "dynamic_lookup", "-Wl,-dead_strip",
                 "-Wl,-exported_symbol,_napi_register_module_v1",
                 "-Wl,-exported_symbol,_node_api_module_get_api_version_v1"]
        strip = ["strip", "-x"]
    else:
        flags = ["-shared", "-Wl,--exclude-libs,ALL", "-Wl,--gc-sections"]
        strip = ["strip", "--strip-unneeded"]
    subprocess.run([
        os.environ.get("CC", "cc"), "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-fPIC", "-fvisibility=hidden",
        *flags, *extra, "-isystem", headers, "-I", ROOT / "bindings/c", BINDING / "native/bigip.c", library,
        "-lpthread", "-ldl", "-lm", "-o", module,
    ], check=True)
    subprocess.run([*strip, module], check=True)
    return module


def compile_source():
    """Put the JavaScript and the declarations of the package in bindings/js/dist."""
    if not (BINDING / "node_modules/typescript").is_dir():
        subprocess.run(["npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"], cwd=BINDING, check=True)
    subprocess.run(["npm", "run", "--silent", "build"], cwd=BINDING, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path, help="libbigip_control_c.a")
    parser.add_argument("output", type=Path, nargs="?",
                        help="a folder for the module only; without it, the module and dist go in bindings/js")
    args = parser.parse_args()
    build(args.library, args.output or BINDING / "native")
    if not args.output:
        compile_source()
