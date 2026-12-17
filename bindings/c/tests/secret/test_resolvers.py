# SPDX-License-Identifier: MIT

"""The built-in resolvers of C and C++ give the answers in fixtures/secrets/expected.json."""

import json
import os
from pathlib import Path
import subprocess
import sys

FIXTURES = Path(__file__).resolve().parents[4] / "fixtures/secrets"
EXPECTED = json.loads((FIXTURES / "expected.json").read_text(encoding="utf-8"))
VALUE = "sentinel-hunter2"


def main():
    program = sys.argv[sys.argv.index("--") + 1:]

    def ask(kind, location, *arguments, **variables):
        return subprocess.run([*program, kind, location, *map(str, arguments)], env={**os.environ, **variables},
                              capture_output=True, encoding="utf-8", timeout=120, check=False)

    def gives(expected, *request, **variables):
        result = ask(*request, **variables)
        answer = "not_found" if expected is None else f"={expected}"
        assert (result.returncode, result.stdout) == (0, answer), f"{request}: {result}"

    def refuses(place, *request):
        result = ask(*request)
        assert result.returncode != 0 and not result.stdout, f"{request}: {result}"
        assert result.stderr.startswith(place) and "sentinel" not in result.stderr, f"{request}: {result}"

    for name, kind in (("example.env", "dotenv"), ("example.properties", "key_value")):
        for location, value in EXPECTED[name].items():
            gives(value, kind, location, FIXTURES / name)
    gives("sentinel-path", "dotenv", "shop-api-key", FIXTURES / "example.env", "KV_")
    for name, place in EXPECTED["failures"].items():
        refuses(place, "dotenv" if name.endswith(".env") else "key_value", "good", FIXTURES / name)
    for location, variable in EXPECTED["environment"].items():
        variables = {variable: VALUE, f"BIGIP_{variable}": "prefixed"}
        gives(VALUE, "env", location, **variables)
        gives("prefixed", "env", location, "BIGIP_", **variables)
    gives(None, "env", "sentinel-absent")
    arguments = EXPECTED["arguments"]
    for location, value in arguments["expected"].items():
        gives(value, "arguments", location, *arguments["given"])
    for refused in arguments["refused"]:
        refuses("an argument after --secret", "arguments", "checkout-probe", *refused)
    print("The built-in resolvers gave the expected answers")


if __name__ == "__main__":
    main()
