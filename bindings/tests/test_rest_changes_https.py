# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""A client that permits changes sends each kind of change to each route over HTTPS, and a default client sends none."""

from functools import partial
from http import HTTPStatus
import json
import os
import subprocess
import sys

from test_rest_catalogue import fixture
from test_rest_catalogue_https import CatalogueHandler, rest_routes
from test_rest_fixture import AUTHORIZATION, serve_https


METHODS = ("POST", "PATCH", "PUT", "DELETE")


class ChangeHandler(CatalogueHandler):
    def change(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.reject("missing authentication")
            return
        if bool(body) != (self.headers.get("Content-Type") == "application/json"):
            self.reject("unexpected content type")
            return
        self.requests.append((self.command, self.path, json.loads(body) if body else None))
        self.send_response(HTTPStatus.OK)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    do_POST = do_PATCH = do_PUT = do_DELETE = change


def main():
    command = sys.argv[1:]
    if not command:
        raise SystemExit("supply the change fixture client command")
    templates = sorted(row["path"] for row in rest_routes())
    bound = [fixture(template) for template in templates]
    expected = [(method, target, None if method == "DELETE" else {"description": template})
                for template, (_, target) in zip(templates, bound) for method in METHODS]
    requests, errors = [], []
    with serve_https(partial(ChangeHandler, set(), requests, errors)) as port:
        result = subprocess.run(command, env=dict(os.environ, BIGIP_REST_FIXTURE_PORT=str(port)),
                                input="".join(f"{columns}\n" for columns, _ in bound),
                                encoding="utf-8", capture_output=True, timeout=600, check=False)
    if errors or result.returncode:
        raise SystemExit(f"change client failed: {errors[:1]} {result.stderr}")
    if result.stdout.splitlines() != templates:
        raise SystemExit("the client did not examine each route")
    for observed, wanted in zip(requests, expected):
        if observed != wanted:
            raise SystemExit(f"expected {wanted!r}, server saw {observed!r}")
    if len(requests) != len(expected):
        raise SystemExit(f"expected {len(expected)} requests, server saw {len(requests)}")
    print(f"Verified {len(expected)} REST changes to {len(templates)} routes through loopback HTTPS")


if __name__ == "__main__":
    main()
