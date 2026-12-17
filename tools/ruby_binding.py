# SPDX-License-Identifier: MIT

"""Build the native module of the Ruby binding for one or more Ruby interpreters."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXTENSION = ROOT / "bindings/ruby/ext/bigip_native"


def rubies():
    """BIGIP_RUBIES has the paths of the interpreters, as in PATH. The default is ruby."""
    return [path for path in os.environ.get("BIGIP_RUBIES", "ruby").split(os.pathsep) if path]


def build(library, output, interpreters=None):
    """Put a module in OUTPUT/VERSION for each interpreter."""
    for ruby in interpreters or rubies():
        version, suffix = subprocess.check_output(
            [ruby, "-rrbconfig", "-e", "puts RbConfig::CONFIG.values_at('ruby_version', 'DLEXT')"],
            text=True).split()
        with tempfile.TemporaryDirectory() as scratch:
            subprocess.run([
                ruby, EXTENSION / "extconf.rb", f"--with-bigip-include={ROOT / 'bindings/c'}",
                f"--with-bigip-library={Path(library).resolve()}",
            ], cwd=scratch, check=True)
            subprocess.run([os.environ.get("MAKE", "make")], cwd=scratch, check=True)
            folder = Path(output) / version
            folder.mkdir(parents=True, exist_ok=True)
            module = folder / f"bigip_native.{suffix}"
            shutil.copy2(Path(scratch) / module.name, module)
            strip = ["strip", "-x"] if sys.platform == "darwin" else ["strip", "--strip-unneeded"]
            subprocess.run([*strip, module], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path, help="libbigip_control_c.a")
    parser.add_argument("output", type=Path, nargs="?", default=ROOT / "bindings/ruby/lib/bigip/native")
    args = parser.parse_args()
    build(args.library, args.output)
