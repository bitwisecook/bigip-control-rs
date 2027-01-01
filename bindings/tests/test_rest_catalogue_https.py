# SPDX-License-Identifier: MIT

"""Each read method in the catalogue sends the correct request and returns the exact response over HTTPS."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from functools import partial
from http import HTTPStatus
from itertools import zip_longest
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit

from test_rest_catalogue import fixture
from test_private_ca import authority, serve
from test_rest_fixture import IDENTITY, TokenHandler

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from binding_catalogue import rest_routes, route_methods  # noqa: E402


READ_METHODS = ("GET", "HEAD", "OPTIONS")
BODY = b" \x00\xff\n"
QUERY = "%24select=fullPath%2Cgeneration&name=a%20%26%20b"


@dataclass(frozen=True)
class Case:
    number: int
    method: str
    template: str

    @property
    def key(self):
        return f"rest:{self.method} {self.template}"

    def exchange(self):
        columns, target = fixture(self.template)
        return f"{self.number}\t{self.method}\t{columns}", (self.method, f"{target}?{QUERY}&probe={self.number}")


def cases():
    templates = ((row["path"], route_methods(row)) for row in rest_routes())
    requests = sorted((template, method) for template, methods in templates for method in READ_METHODS if method in methods)
    return [Case(number, method, template) for number, (template, method) in enumerate(requests, 1)]


class CatalogueHandler(TokenHandler):
    protocol_version = "HTTP/1.1"
    wbufsize = 65536

    def __init__(self, expected, requests, errors, *args):
        self.expected = expected
        self.errors = errors
        super().__init__(requests, *args)

    def setup(self):
        super().setup()
        self.connection.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    def reject(self, reason):
        self.errors.append((self.command, self.path, reason))
        self.send(HTTPStatus.BAD_REQUEST)

    def inspect(self):
        if not self.authenticated():
            self.reject("missing authentication")
            return
        if self.headers.get("Transfer-Encoding") or self.headers.get("Content-Length", "0") != "0":
            self.reject("unexpected request body")
            return
        if self.command == "GET" and self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
            return
        target = urlsplit(self.path)
        if target.scheme or target.netloc or target.fragment or (self.command, self.path) not in self.expected:
            self.reject("unexpected target or method")
            return
        self.requests.append((self.command, self.path))
        head = self.command == "HEAD"
        self.send_response(HTTPStatus.FORBIDDEN if head else HTTPStatus.OK)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", "0" if head else str(len(BODY)))
        self.send_header("X-Fixture", "first")
        self.send_header("X-Fixture", "second")
        self.end_headers()
        if not head:
            self.wfile.write(BODY)

    do_GET = inspect
    do_HEAD = inspect
    do_OPTIONS = inspect


def verify(command, entries, *, empty_path=False):
    exchanges = [entry.exchange() for entry in entries]
    requests = []
    errors = []
    handler = partial(CatalogueHandler, {exchange for _, exchange in exchanges}, requests, errors)
    with TemporaryDirectory() as work:
        folder = Path(work)
        issuer = authority(folder, "REST catalogue test CA")
        with serve(folder, issuer, handler) as port:
            env = dict(os.environ, BIGIP_REST_FIXTURE_PORT=str(port), BIGIP_REST_FIXTURE_CA=str(issuer[0]))
            if empty_path:
                env["PATH"] = ""
            try:
                result = subprocess.run(command, env=env, input="\n".join(line for line, _ in exchanges) + "\n",
                                        encoding="utf-8", capture_output=True, timeout=600, check=False)
            except subprocess.TimeoutExpired as error:
                completed = len((error.stdout or b"").splitlines())
                raise SystemExit(f"catalogue HTTPS client timed out after {completed} of {len(entries)} requests") from error
    if errors:
        raise SystemExit(f"unexpected catalogue request: {errors[0]}")
    if result.returncode:
        raise SystemExit(f"catalogue HTTPS client failed: {result.stderr}")
    output = result.stdout.splitlines()
    for entry, observed, expected, actual in zip_longest(entries, requests, exchanges, output):
        if entry is None or expected is None or observed != expected[1] or actual != str(entry.number):
            raise SystemExit(f"catalogue HTTPS mismatch for {entry}: server saw {observed!r}, client returned {actual!r}")
    return sorted(entry.key for entry in entries)


def verify_concurrent(command, entries, jobs, *, empty_path=False):
    check = partial(verify, command, empty_path=empty_path)
    if jobs == 1:
        return check(entries)
    batches = [entries[offset::jobs] for offset in range(jobs)]
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        reports = list(pool.map(check, batches))
    return sorted(item for report in reports for item in report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, help="write the verified inventory keys as JSON")
    parser.add_argument("--jobs", type=int, default=1, help="run independent fixture clients on separate loopback ports")
    parser.add_argument("--empty-path", action="store_true", help="run the client with an empty PATH")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the catalogue HTTPS fixture client command")
    entries = cases()
    if not entries:
        raise SystemExit("the v21 catalogue has no read methods")
    if not 1 <= args.jobs <= len(entries):
        parser.error("--jobs must be positive and no larger than the catalogue")
    checked = verify_concurrent(command, entries, args.jobs, empty_path=args.empty_path)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(checked, indent=2) + "\n", encoding="utf-8")
    print(f"Verified {len(checked)} REST requests and responses through loopback HTTPS")


if __name__ == "__main__":
    main()
