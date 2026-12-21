# SPDX-License-Identifier: MIT

"""A topology read over SSH runs only the four managed tmsh list commands."""

import argparse
import json
import os
from pathlib import Path
import select
import subprocess
from tempfile import TemporaryDirectory

EXPECTED = {
    "tmsh list ltm virtual /Tenant/App/checkout",
    "tmsh list ltm pool /Tenant/App/backend",
    "tmsh list ltm rule /Tenant/App/policy",
    "tmsh list ltm monitor tcp /Tenant/App/check",
}


def check_topology(output):
    topology = json.loads(output)
    rules = topology.pop("rules")
    if len(rules) != 1 or rules[0]["path"] != "/Tenant/App/policy" or "HTTP_REQUEST" not in rules[0]["source"]:
        raise SystemExit(f"unexpected iRules: {rules}")
    expected = {
        "destination": {"address": "2001:db8::10", "routeDomain": 0, "port": 443},
        "pool": {
            "path": "/Tenant/App/backend",
            "members": [{"name": "/Tenant/App/192.0.2.21:8443", "address": "192.0.2.21", "port": 8443}],
            "monitorMode": "all_of",
            "monitors": [{"path": "/Tenant/App/check", "type": "tcp", "interval": 5, "timeout": 16}],
        },
    }
    if topology != expected:
        raise SystemExit(f"unexpected managed topology: {topology}")


def check_topology_lines(output):
    expected = {
        "destination /Tenant/App/[2001:db8::10%0]:443",
        "family 6",
        "route domain 0",
        "port 443",
        "rule /Tenant/App/policy",
        "pool /Tenant/App/backend",
        "member /Tenant/App/192.0.2.21:8443",
        "member endpoint /Tenant/App/192.0.2.21:8443",
        "monitor policy all_of",
        "monitor /Tenant/App/check tcp interval 5 timeout 16",
    }
    missing = expected.difference(output.splitlines())
    if missing or "HTTP_REQUEST" not in output:
        raise SystemExit(f"unexpected managed topology, missing {sorted(missing)}: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    checks = parser.add_mutually_exclusive_group()
    checks.add_argument("--check-topology-output", dest="check", action="store_const", const=check_topology)
    checks.add_argument("--check-topology-lines", dest="check", action="store_const", const=check_topology_lines)
    parser.add_argument("--raw-change", action="store_true", help="expect the canonical raw SSH change")
    parser.add_argument("server", type=Path)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    with TemporaryDirectory() as work:
        key = Path(work) / "host-key"
        trust = Path(work) / "known_hosts"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key], check=True)
        with subprocess.Popen([args.server, key], text=True, stdout=subprocess.PIPE) as server:
            try:
                ready, _, _ = select.select([server.stdout], [], [], 10)
                if not ready:
                    raise RuntimeError("SSH fixture did not report its listening port")
                port = int(server.stdout.readline())
                key_type, key_bytes, *_ = key.with_suffix(".pub").read_text().split()
                trust.write_text(f"[127.0.0.1]:{port} {key_type} {key_bytes}\n", encoding="utf-8")
                env = dict(os.environ, BIGIP_SSH_FIXTURE_PORT=str(port), BIGIP_SSH_FIXTURE_KNOWN_HOSTS=str(trust))
                if args.raw_change:
                    env["BIGIP_SSH_FIXTURE_RAW_CHANGE"] = "1"
                if args.check:
                    env.update(
                        BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                        BIGIP_SSH_PORT=str(port), BIGIP_KNOWN_HOSTS=str(trust),
                    )
                result = subprocess.run(
                    command, env=env, check=True, timeout=180,
                    stdout=subprocess.PIPE if args.check else None, text=True,
                )
                if args.check:
                    args.check(result.stdout)
            finally:
                server.terminate()
                records, _ = server.communicate(timeout=10)
        expected = EXPECTED
        if args.raw_change:
            expected = expected | {"tmsh modify ltm pool /Tenant/App/backend description maintained"}
        if set(records.splitlines()) != expected:
            raise SystemExit(f"unexpected tmsh fixture reads: {records}")
        if args.raw_change:
            print("SSH fixture: four managed reads and one raw change matched")
        else:
            print("SSH fixture: all four managed tmsh commands matched")


if __name__ == "__main__":
    main()
