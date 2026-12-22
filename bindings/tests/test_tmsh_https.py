# SPDX-License-Identifier: MIT

"""A topology read over the iControl REST utility runs only the four managed tmsh list commands."""

import argparse
from functools import partial
from hashlib import sha256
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
STATUS = "__tcl_lsp_tmsh_status="


def expected_requests():
    snapshot = SNAPSHOT.read_text(encoding="utf-8")
    for command in EXPECTED:
        header = command.removeprefix("tmsh list ") + " {"
        body = snapshot.split(header, 1)[1].split("\n}\n", 1)[0]
        args = (
            f'-c "if {command} 2>&1; then printf \'\\n{STATUS}ok\\n\'; '
            f'else printf \'\\n{STATUS}failed\\n\'; fi"'
        )
        yield args, (command, f"{header}{body}\n}}\n\n{STATUS}ok\n")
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


def verify_query(command, protocol):
    read = "tmsh -q list ltm pool /Common/web"
    all_properties = read + " all-properties"
    text = "ltm pool /Common/web { description {fixture} }\n"
    warning = "ltm/pool is deprecated"

    replies = {
        modern_arguments(all_properties): (all_properties,
                                    'Syntax Error: unexpected argument "all-properties"\n'
                                    '\n__bigip_shell_status=1\n'),
        modern_arguments(read): (read, f"[api-status-warning] {warning}\n{text}\n__bigip_shell_status=0\n"),
    }
    requests = []
    with serve_https(partial(TmshHandler, replies, requests)) as port:
        if protocol:
            message = {"version": 1, "operation": "tmsh_read", "input": {
                "driver": {"kind": "rest", "tmsh": True, "host": "127.0.0.1", "port": port,
                           "username": "reader", "password": "fixture", "verify_tls": False},
                "query": {"action": "list", "component": "ltm pool", "name": "/Common/web"},
            }}
            result = subprocess.run(command, input=json.dumps(message), text=True, capture_output=True,
                                    check=True, timeout=30)
            reply = json.loads(result.stdout)["result"]
            assert reply["text"] == text and reply["warnings"] == [warning], reply
            assert reply["options"] == [] and reply["entries"][0]["name"] == "/Common/web", reply
        else:
            env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader",
                       BIGIP_PASSWORD="fixture", BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
            result = subprocess.run([*command, "ltm pool", "/Common/web"], env=env, text=True,
                                    capture_output=True, check=True, timeout=30)
            assert result.stdout == text and result.stderr == warning + "\n", result
    assert requests == [all_properties, read], requests
    print("HTTPS fixture: native tmsh query retained warnings and retried the refused option")


def verify_observation(command):
    name = "/Tenant/App/checkout"
    read = f"tmsh -q list ltm virtual {name}"
    text = f"ltm virtual {name} {{\n    pool /Tenant/App/backend\n    rules {{ /Tenant/App/policy }}\n}}\n"
    replies = {modern_arguments(read): (read, text + "\n__bigip_shell_status=0\n")}
    requests = []
    with serve_https(partial(TmshHandler, replies, requests)) as port:
        message = {"version": 1, "operation": "managed_observe", "input": {
            "driver": {"kind": "rest", "tmsh": True, "host": "127.0.0.1", "port": port,
                       "username": "reader", "password": "fixture", "verify_tls": False},
            "id": {"authority": "site", "kind": "ltm/virtual", "name": name, "parent": None},
            "fields": ["pool", "rule_paths"],
        }}
        result = subprocess.run(command, input=json.dumps(message), text=True, capture_output=True,
                                check=True, timeout=30)
    reply = json.loads(result.stdout)["result"]
    assert reply["writer"] == "machineId:sdk-fixture", reply
    observed = reply["observation"]
    assert observed["revision"] == "tmsh:" + sha256(text.encode()).hexdigest(), observed
    assert observed["value"] == {"pool": "/Tenant/App/backend", "rule_paths": ["/Tenant/App/policy"]}, observed
    assert requests == [read], requests
    print("HTTPS fixture: managed tmsh observation matched the requested fields and revision")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    checks = parser.add_mutually_exclusive_group()
    checks.add_argument("--check-topology-lines", action="store_true", help="check the native example's line output")
    checks.add_argument("--self-check", action="store_true", help="the fixture client checks its own topology")
    checks.add_argument("--virtual-configuration", action="store_true", help="check the combined virtual read example")
    checks.add_argument("--driver-query", action="store_true", help="check the driver query example")
    checks.add_argument("--protocol-query", action="store_true", help="check a native protocol tmsh read")
    checks.add_argument("--managed-observation", action="store_true", help="check a native tmsh object observation")
    parser.add_argument("--loaded", action="store_true", help="the client reads a loaded view")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    if args.driver_query or args.protocol_query:
        verify_query(command, args.protocol_query)
        return
    if args.managed_observation:
        verify_observation(command)
        return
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
