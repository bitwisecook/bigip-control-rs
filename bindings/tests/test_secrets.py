# SPDX-License-Identifier: MIT

"""Runs the secrets example of a language with a map, a manifest and a directory of secrets.

With `--taxonomy-codes`, the example prints the code of the taxonomy in place of the reason.
"""

from pathlib import Path
import json
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
VALUE = "sentinel-hunter2"

MAP = """
[sources.mounted]
kind = "file"
directory = {directory}
allow = [{{ application = "checkout", locations = ["shop/*"] }}]

[sources.vault-prod]
kind = "vault"
allow = [{{ application = "checkout", locations = ["kv/shop/*"] }}]

[secrets.checkout-probe]
source = "mounted"
secret = "shop/probe"
"""

# The token in the manifest, and the answer of the agent.
CASES = [
    ({"secret": "checkout-probe"}, f"checkout-probe {len(VALUE)} bytes"),
    ({"secret": "other"}, "other unknown_secret"),
    ({"secret": "shop/probe", "source": "mounted", "version": "12"},
     f"shop/probe in mounted version 12 {len(VALUE)} bytes"),
    ({"secret": "bank/key", "source": "mounted"}, "bank/key in mounted not_allowed"),
    ({"secret": "shop/../bank/key", "source": "mounted"}, "shop/../bank/key in mounted invalid_location"),
    ({"secret": "shop/empty", "source": "mounted"}, "shop/empty in mounted invalid_value"),
    ({"secret": "shop/encrypted", "source": "mounted"}, "shop/encrypted in mounted invalid_value"),
    ({"secret": "shop/missing", "source": "mounted"}, "shop/missing in mounted not_found"),
    ({"secret": "kv/shop/probe", "source": "vault-prod"}, "kv/shop/probe in vault-prod no_resolver"),
    ({"secret": "shop/probe", "source": "none"}, "shop/probe in none unknown_source"),
]


def run(program, *arguments):
    result = subprocess.run([*program, *map(str, arguments)], capture_output=True, text=True, timeout=120)
    output = result.stdout + result.stderr
    assert VALUE not in output, "the program printed a secret"
    return result


def with_code(answer):
    """The answer with `bigip.secret.not-found` in place of `not_found`."""
    token, _, reason = answer.rpartition(" ")
    return answer if reason == "bytes" else f"{token} bigip.secret.{reason.replace('_', '-')}"


def main():
    split = sys.argv.index("--")
    program = sys.argv[split + 1:]
    codes = "--taxonomy-codes" in sys.argv[:split]
    document = json.loads((ROOT / "fixtures/estate/checkout-rehearsal.json").read_text())
    manifest = document["manifest"]
    virtual = next(item for item in manifest["objects"] if item["id"]["kind"] == "ltm/virtual")
    virtual["desired"]["probes"] = [{"password": token} for token, _ in CASES]
    authority = virtual["id"]["authority"]
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        for name, text in (("shop/probe", VALUE), ("bank/key", VALUE), ("shop/empty", ""),
                           ("shop/encrypted", f"$M$ab${VALUE}")):
            (folder / name).parent.mkdir(exist_ok=True)
            (folder / name).write_text(text + "\n")
        secret_map, plan = folder / "agent.toml", folder / "manifest.json"
        secret_map.write_text(MAP.format(directory=json.dumps(str(folder))))
        plan.write_text(json.dumps(manifest))

        result = run(program, secret_map, plan)
        assert result.returncode == 0, result.stderr
        expected = sorted(f"{authority} {with_code(answer) if codes else answer}" for _, answer in CASES)
        assert sorted(result.stdout.splitlines()) == expected, result.stdout

        # A program must report an error in the map or the plan, and not its text.
        secret_map.write_text(MAP.format(directory=json.dumps(str(folder))) + f'password = "{VALUE}"\n')
        assert run(program, secret_map, plan).returncode != 0
        secret_map.write_text(MAP.format(directory=json.dumps(str(folder))))
        virtual["desired"]["password"] = VALUE
        plan.write_text(json.dumps(manifest))
        assert run(program, secret_map, plan).returncode != 0
    print("The agent gave the permitted secrets, and the program printed none of them")


if __name__ == "__main__":
    main()
