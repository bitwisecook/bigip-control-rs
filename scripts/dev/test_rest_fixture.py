# SPDX-License-Identifier: MIT

"""Exercise SDK route calls against a read-only HTTPS fixture on loopback."""

import argparse
from base64 import b64encode
from functools import partial
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import ssl
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import parse_qs, urlsplit

COLLECTION = "/mgmt/tm/ltm/virtual"
INSTANCE = f"{COLLECTION}/~Tenant~Apps~checkout"
VIRTUAL = {
    "name": "checkout", "partition": "Tenant", "subPath": "Apps", "fullPath": "/Tenant/Apps/checkout",
    "destination": "/Tenant/Apps/192.0.2.10:443", "pool": "/Tenant/Apps/backend",
}
IDENTITY = {
    "/mgmt/tm/sys/version": {"entries": {"version": {"nestedStats": {"entries": {
        "Version": {"description": "21.1.0"}, "Build": {"description": "0.0.26"},
    }}}}},
    "/mgmt/tm/cm/device": {"items": [{"selfDevice": True, "machineId": "sdk-fixture"}]},
}
AUTHORIZATION = "Basic " + b64encode(b"reader:fixture").decode("ascii")


class Handler(BaseHTTPRequestHandler):
    def __init__(self, requests, *args):
        self.requests = requests
        super().__init__(*args)

    def send(self, status, body=None, headers=()):
        payload = b"" if body is None else json.dumps(body).encode()
        self.send_response(status)
        if body is not None:
            self.send_header("Content-Type", "application/json")
        if status != HTTPStatus.NO_CONTENT:
            self.send_header("Content-Length", str(len(payload)))
        for key, value in headers:
            self.send_header(key, value)
        self.end_headers()
        if payload:
            self.wfile.write(payload)

    def do_GET(self):
        target = urlsplit(self.path)
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if target.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[target.path])
            return
        if target.path == COLLECTION and parse_qs(target.query) == {
            "$select": ["name,partition,destination,pool"], "$top": ["10"],
        }:
            self.requests.append(("GET", target.path))
            self.send(HTTPStatus.OK, {"items": [VIRTUAL]}, (("Set-Cookie", "a=1"), ("Set-Cookie", "b=2")))
        elif target.path == INSTANCE and not target.query:
            self.requests.append(("GET", target.path))
            self.send(HTTPStatus.OK, VIRTUAL)
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected fixture GET"})

    def do_OPTIONS(self):
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path in {COLLECTION, INSTANCE}:
            self.requests.append(("OPTIONS", self.path))
            self.send(HTTPStatus.NO_CONTENT, headers=(("Allow", "GET, OPTIONS"),))
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected fixture OPTIONS"})

    def log_message(self, *_):
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    with TemporaryDirectory() as work:
        cert = Path(work) / "cert.pem"
        key = Path(work) / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec",
                        "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1",
                        "-subj", "/CN=localhost", "-keyout", key, "-out", cert],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        requests = []
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, requests)) as server:
            server.socket = context.wrap_socket(server.socket, server_side=True)
            thread = Thread(target=server.serve_forever)
            thread.start()
            try:
                env = dict(os.environ, BIGIP_REST_FIXTURE_PORT=str(server.server_port))
                subprocess.run(command, env=env, check=True, timeout=180)
            finally:
                server.shutdown()
                thread.join()
    expected = {(verb, path) for verb in ("GET", "OPTIONS") for path in (COLLECTION, INSTANCE)}
    if set(requests) != expected or len(requests) != len(expected):
        raise SystemExit(f"unexpected fixture exchange: {requests}")


if __name__ == "__main__":
    main()
