# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""A binding releases the objects of the program when the library refuses to register a callback.

    test_refused_registration.py -- COMMAND...

The command links the library of refusing_library.py. It gives an adaptor an exchange, a resolver
and a credentials function, of which the library refuses the one that BIGIP_TEST_REFUSE names. It
then drops its own references, and prints the line `released` when nothing else holds the three objects.
"""

import argparse
import os
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", nargs="+")
    args = parser.parse_args()
    for name in ("exchange", "resolver", "credentials"):
        result = subprocess.run(args.command, env=dict(os.environ, BIGIP_TEST_REFUSE=name), capture_output=True,
                                text=True, timeout=300, check=False)
        assert result.returncode == 0 and "released" in result.stdout.splitlines(), (
            f"{name}: {result.stdout}{result.stderr}")
    print("The binding released its callbacks after each refused registration")


if __name__ == "__main__":
    main()
