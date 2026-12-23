# SPDX-License-Identifier: MIT

"""A topology read over the iControl REST utility runs only the four managed tmsh list commands."""

import argparse
from functools import partial
from http import HTTPStatus
from ipaddress import ip_address
import json
import os
from pathlib import Path
import re
import subprocess

from test_rest_fixture import TokenHandler, only, serve_https
from test_tmsh_fixture import EXPECTED, check_topology, check_topology_lines


SNAPSHOT = Path(__file__).resolve().parents[2] / "fixtures/archive-objects.scf"
# A load also looks for the fence of a transaction. This device has none.
FENCE = "cd / ; list ltm data-group internal /Tenant/bigip_fence"


def expected_requests():
    snapshot = SNAPSHOT.read_text(encoding="utf-8")
    for command in EXPECTED:
        header = command.removeprefix("tmsh list ") + " {"
        body = snapshot.split(header, 1)[1].split("\n}\n", 1)[0]
        native = command.replace("tmsh list ", "tmsh -q list ", 1)
        loaded = f"tmsh -q -c 'cd / ; {command.removeprefix('tmsh ')} all-properties'"
        for line in (native, loaded):
            yield modern_arguments(line), (command, f"{header}{body}\n}}\n\n__bigip_shell_status=0\n")


class TmshHandler(TokenHandler):
    def __init__(self, expected, requests, *args):
        self.expected = expected
        super().__init__(requests, *args)

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.login(payload):
            return
        if not self.authenticated():
            self.requests.append("unexpected POST authentication")
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if FENCE in payload.get("utilCmdArgs", ""):
            self.send(HTTPStatus.OK, {"kind": "tm:util:bash:runstate", "command": "run",
                                      "commandResult": "\n__bigip_shell_status=0\n"})
            return
        match = self.expected.get(payload.get("utilCmdArgs"))
        if self.path != "/mgmt/tm/util/bash" or payload.get("command") != "run" or match is None:
            self.requests.append("unexpected REST utility command")
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected tmsh fixture request"})
            return
        command, output = match
        self.requests.append(command)
        self.send(HTTPStatus.OK, {
            "kind": "tm:util:bash:runstate", "command": "run", "commandResult": output,
        })


def modern_arguments(line):
    script = f'''( {line} ) 2>&1; printf '\\n__bigip_shell_status=%s\\n' "$?"'''
    return '-c "' + script.replace('\\', '\\\\').replace('"', '\\"') + '"'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    checks = parser.add_mutually_exclusive_group()
    checks.add_argument("--check-topology-lines", action="store_true", help="check the native example's line output")
    checks.add_argument("--self-check", action="store_true", help="the fixture client checks its own topology")
    checks.add_argument("--virtual-configuration", action="store_true", help="check the combined virtual read example")
    parser.add_argument("--loaded", action="store_true", help="the client reads a loaded view")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    requests = []
    with serve_https(partial(TmshHandler, dict(expected_requests()), requests)) as port:
        env = dict(os.environ, BIGIP_TMSH_TRANSPORT="rest", BIGIP_HOST="127.0.0.1",
                   BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        result = subprocess.run(command, env=env, check=True, text=True,
                                stdout=None if args.self_check else subprocess.PIPE, timeout=180)
    if args.virtual_configuration:
        revision = "[0-9]+" if args.loaded else "tmsh:[0-9a-f]{64}"
        expected = rf"0 443 {revision}\npool /Tenant/App/backend\nrule /Tenant/App/policy\n"
        address, _, fields = result.stdout.partition(" ")
        if not re.fullmatch(expected, fields) or ip_address(address) != ip_address("2001:db8::10"):
            raise SystemExit(f"unexpected virtual configuration: {result.stdout!r}")
        if not only(requests, "tmsh list ltm virtual /Tenant/App/checkout", args.loaded):
            raise SystemExit(f"unexpected tmsh requests for one virtual observation: {requests}")
        print("HTTPS fixture: virtual configuration matched one tmsh read")
    else:
        if args.check_topology_lines:
            check_topology_lines(result.stdout)
        elif not args.self_check:
            check_topology(result.stdout)
        if set(requests) != EXPECTED:
            raise SystemExit(f"unexpected tmsh fixture reads: {requests}")
        print("HTTPS fixture: all four managed tmsh commands matched")


if __name__ == "__main__":
    main()
