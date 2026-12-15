# SPDX-License-Identifier: MIT

"""Check tmsh topology reads through the native iControl REST HTTPS transport."""

import argparse
from functools import partial
from http import HTTPStatus
import json
import os
from pathlib import Path
import subprocess

from test_rest_fixture import AUTHORIZATION, Handler, serve_https
from test_tmsh_fixture import EXPECTED, check_topology


SNAPSHOT = Path(__file__).resolve().parents[2] / "wrapper/examples/archive-objects.scf"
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


class TmshHandler(Handler):
    def __init__(self, expected, requests, *args):
        self.expected = expected
        super().__init__(requests, *args)

    def do_POST(self):
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        match = self.expected.get(payload.get("utilCmdArgs"))
        if self.path != "/mgmt/tm/util/bash" or payload.get("command") != "run" or match is None:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected tmsh fixture request"})
            return
        command, output = match
        self.requests.append(command)
        self.send(HTTPStatus.OK, {
            "kind": "tm:util:bash:runstate", "command": "run", "commandResult": output,
        })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("example", type=Path)
    parser.add_argument("virtual")
    args = parser.parse_args()
    requests = []
    with serve_https(partial(TmshHandler, dict(expected_requests()), requests)) as port:
        env = dict(os.environ, BIGIP_TMSH_TRANSPORT="rest", BIGIP_HOST="127.0.0.1",
                   BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        result = subprocess.run([args.example, args.virtual], env=env, check=True,
                                text=True, stdout=subprocess.PIPE, timeout=30)
    check_topology(result.stdout)
    if set(requests) != EXPECTED:
        raise SystemExit(f"unexpected tmsh fixture reads: {requests}")
    print("HTTPS fixture: all four managed tmsh commands matched")


if __name__ == "__main__":
    main()
