# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""An old native library in a new package gives one clear error when it loads.

    test_abi_version.py ROOT FILE -- COMMAND...

The command loads the binding in the current folder. It runs two times in a copy of ROOT: as it
is, and with the next version of the ABI in FILE, so that the native library is the old one.
"""

import argparse
from pathlib import Path
import os
import re
import shutil
import subprocess
import tempfile

VERSION = re.compile(r"(abi_version\s*(?:=\s*)?)(\d+)", re.IGNORECASE)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root", type=Path)
    parser.add_argument("file")
    parser.add_argument("command", nargs="+")
    args = parser.parse_args()
    # Python finds a stale cache by the time in seconds, and the change can come in the same second.
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
    with tempfile.TemporaryDirectory() as folder:
        copy = Path(folder, "package")
        shutil.copytree(args.root, copy, ignore=shutil.ignore_patterns("node_modules", "target", "__pycache__"))
        result = subprocess.run(args.command, cwd=copy, env=env, capture_output=True, text=True, timeout=120, check=False)
        assert result.returncode == 0, result

        source = copy / args.file
        text = source.read_text("utf-8")
        versions = list(VERSION.finditer(text))
        assert len(versions) == 1, f"{args.file} has {len(versions)} versions of the ABI"
        version = int(versions[0][2])
        required = version + 1
        text = VERSION.sub(lambda found: f"{found[1]}{required}", text)
        source.write_text(text, encoding="utf-8")
        result = subprocess.run(args.command, cwd=copy, env=env, capture_output=True, text=True, timeout=120, check=False)
        output = result.stdout + result.stderr
        assert result.returncode != 0, result
        for part in ("bigip.abi.version", f"has version {version} ", f"version {required}", "from the same release"):
            assert part in output, output
    print("The package refused a native library with another version of the ABI")


if __name__ == "__main__":
    main()
