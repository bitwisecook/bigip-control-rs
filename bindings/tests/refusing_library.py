# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Makes a copy of a native library of the bindings that can refuse to register a callback.

    refusing_library.py LIBRARY FOLDER

A binding always gives a function, so the library never refuses one of its registrations. A
binding that links the copy gets that failure when BIGIP_TEST_REFUSE is `exchange`, `resolver` or
`credentials`. refuse.c has the functions. It needs GNU objcopy, so it runs on Linux only.
"""

import argparse
import os
from pathlib import Path
import subprocess

FOLDER = Path(__file__).resolve().parent
NAMES = ("exchange_new", "secret_resolver_new", "providers_set_credentials")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("library", type=Path)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    args.folder.mkdir(parents=True, exist_ok=True)
    output = args.folder / args.library.name
    refuse = args.folder / "refuse.o"
    subprocess.run([os.environ.get("CC", "cc"), "-std=c11", "-Wall", "-Wextra", "-Werror", "-fPIC", "-I",
                    FOLDER.parent, "-c", FOLDER / "refuse.c", "-o", refuse], check=True)
    renames = [f"--redefine-sym=bigip_{name}=bigip_real_{name}" for name in NAMES]
    subprocess.run(["objcopy", "--strip-debug", *renames, args.library, output], check=True)
    subprocess.run(["ar", "r", output, refuse], check=True)


if __name__ == "__main__":
    main()
