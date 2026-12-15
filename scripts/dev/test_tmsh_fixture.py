# SPDX-License-Identifier: MIT

"""Run a native SDK through the loopback SSH read fixture."""

import argparse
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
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
                subprocess.run(command, env=env, check=True, timeout=180)
            finally:
                server.terminate()
                records, _ = server.communicate(timeout=10)
        if set(records.splitlines()) != EXPECTED:
            raise SystemExit(f"unexpected tmsh fixture reads: {records}")
        print("SSH fixture: all four managed tmsh commands matched")


if __name__ == "__main__":
    main()
