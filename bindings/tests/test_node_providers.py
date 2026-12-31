# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Node.js reports a credentials function or a resolver that the library refuses.

    test_node_providers.py LIBRARY

The library refuses them only without memory. The test builds a module whose registration fails.
"""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import node_binding  # noqa: E402

PROGRAM = """
import assert from "node:assert/strict";
import * as api from "bigip-control";
import * as sync from "bigip-control/sync";
const open = binding => {
  const driver = new binding.RestDriver(binding.Connection.fixture(binding.FixtureDevice.withPool("/P/x", [])));
  return binding.Adaptor.open({ edge: driver }, { NAME: () => "dummy" });
};
const expected = { name: "InvalidError", code: "bigip.c.argument", message: /the providers refused the WHAT/ };
await assert.rejects(async () => open(api), expected);
assert.throws(() => open(sync), expected);
"""

STUB = """#if !defined(__APPLE__) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif
#include <bigip/control.h>
static inline bool refuse(bigip_providers *providers, ...) { return providers == NULL; }
#define FUNCTION(...) refuse(__VA_ARGS__)
"""

CASES = {
    "credentials": ("bigip_providers_set_credentials", "credentials function"),
    "secrets": ("bigip_providers_set_secrets", "secret resolver"),
}


def main():
    library = Path(sys.argv[1]).resolve()
    for name, (function, what) in CASES.items():
        with tempfile.TemporaryDirectory() as folder:
            package = Path(folder, "package")
            shutil.copytree(ROOT / "bindings/js", package, ignore=shutil.ignore_patterns("node_modules", "native"))
            stub = Path(folder, "refuse.h")
            stub.write_text(STUB.replace("FUNCTION", function), encoding="utf-8")
            node_binding.build(library, package / "native", "-include", stub)
            program = PROGRAM.replace("NAME", name).replace("WHAT", what)
            result = subprocess.run(["node", "--input-type=module", "--eval", program],
                                    cwd=package, capture_output=True, text=True, timeout=120, check=False)
            assert result.returncode == 0, result.stderr
    print("Node.js reports each function that the library refuses")


if __name__ == "__main__":
    main()
