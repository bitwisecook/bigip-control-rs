# SPDX-License-Identifier: MIT

"""The cache example reads the pools for its first load and for the fresh one, and not for the load between them."""

import argparse
from functools import partial
from http import HTTPStatus
import os
import re
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, serve_https

POOLS = "/mgmt/tm/ltm/pool"
ITEMS = [
    {"kind": "tm:ltm:pool:poolstate", "fullPath": f"/Common/{name}", "generation": 1,
     "membersReference": {"link": f"https://localhost{POOLS}/~Common~{name}/members", "isSubcollection": True,
                          "items": [{"fullPath": f"/Common/{name}-{member}:80", "address": f"192.0.2.{member}"}
                                    for member in range(1, count + 1)]}}
    for name, count in (("api", 1), ("web", 2))
]
EXPECTED = re.compile(
    r"/Common/api: 1 members\n/Common/web: 2 members\nthe data is [0-9] seconds old\n"
    r"the device has 2 pools now\n[1-9][0-9]* answers kept, [1-9][0-9]* given\n")


class PoolsHandler(TokenHandler):
    def do_GET(self):
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
        else:
            self.requests.append(self.path)
            if self.path.split("?")[0] == POOLS:
                self.send(HTTPStatus.OK, {"kind": "tm:ltm:pool:poolcollectionstate", "items": ITEMS})
            else:
                self.send(HTTPStatus.NOT_FOUND, {"code": 404, "message": "not in the fixture"})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the example command")
    requests = []
    with serve_https(partial(PoolsHandler, requests)) as port:
        env = dict(os.environ, BIGIP_TMSH_TRANSPORT="rest", BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader",
                   BIGIP_PASSWORD="fixture", BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        result = subprocess.run(command, env=env, check=True, text=True, stdout=subprocess.PIPE, timeout=180)
    if not EXPECTED.fullmatch(result.stdout):
        raise SystemExit(f"unexpected output: {result.stdout!r}")
    # A load that asks the device reads the pools again, to find a change during the load.
    if len(requests) != 4 or len(set(requests)) != 1:
        raise SystemExit(f"expected the reads of two loads: {requests}")
    print("HTTPS fixture: the second load used the cache")


if __name__ == "__main__":
    main()
