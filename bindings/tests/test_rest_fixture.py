# SPDX-License-Identifier: MIT

"""Route calls give the status, repeated headers and exact body of an HTTPS response."""

import argparse
from base64 import b64encode
from contextlib import contextmanager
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


def json_payload(body):
    return b"  " + json.dumps(body).encode() + b"  "


class Handler(BaseHTTPRequestHandler):
    def __init__(self, requests, *args):
        self.requests = requests
        super().__init__(*args)

    def send(self, status, body=None, headers=()):
        payload = b"" if body is None else json_payload(body)
        self.send_response(status)
        if body is not None:
            self.send_header("Content-Type", "application/json")
        if status != HTTPStatus.NO_CONTENT:
            self.send_header("Content-Length", str(len(payload)))
        if self.protocol_version == "HTTP/1.0":
            # Java keeps a connection without this, and its next POST can fail.
            self.send_header("Connection", "close")
        for key, value in headers:
            self.send_header(key, value)
        self.end_headers()
        if payload:
            self.wfile.write(payload)

    def authenticated(self):
        return self.headers.get("Authorization") == AUTHORIZATION

    def do_GET(self):
        target = urlsplit(self.path)
        if not self.authenticated():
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

    def do_HEAD(self):
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path in {COLLECTION, INSTANCE}:
            self.requests.append(("HEAD", self.path))
            self.send(HTTPStatus.OK if self.path == COLLECTION else HTTPStatus.FORBIDDEN)
        else:
            self.send(HTTPStatus.BAD_REQUEST)

    def do_OPTIONS(self):
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path in {COLLECTION, INSTANCE}:
            self.requests.append(("OPTIONS", self.path))
            self.send(HTTPStatus.NO_CONTENT, headers=(("Allow", "GET, OPTIONS"),))
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected fixture OPTIONS"})

    def log_message(self, *_):
        pass


def check_native_output(output):
    lines = output.splitlines()
    exchanges = [line for line in lines if line.startswith((b"GET ", b"HEAD ", b"OPTIONS "))]
    bodies = tuple(json_payload(value) for value in ({"items": [VIRTUAL]}, VIRTUAL))
    expected = [f"GET 200 {len(body)}".encode() for body in bodies]
    expected += [b"HEAD 200 0", b"HEAD 403 0", b"OPTIONS 204 0", b"OPTIONS 204 0"]
    cookies = [line for line in lines if line.lower().startswith(b"set-cookie:")]
    if (exchanges != expected or cookies != [b"set-cookie: a=1", b"set-cookie: b=2"]
            or not all(body in lines for body in bodies)):
        raise SystemExit(f"unexpected native REST output: {output!r}")



class TokenHandler(Handler):
    """Serve the identity and token login used by the canonical REST connections."""

    def authenticated(self):
        return super().authenticated() or self.headers.get("X-F5-Auth-Token") == "tmsh-fixture"

    def permission_denial(self):
        if self.headers.get("X-F5-Auth-Token") == "tmsh-fixture":
            return HTTPStatus.FORBIDDEN
        return HTTPStatus.UNAUTHORIZED

    def login(self, payload):
        if self.path != "/mgmt/shared/authn/login":
            return False
        if payload == {"username": "reader", "password": "fixture", "loginProviderName": "tmos"}:
            count(self.server, 1)
            self.send(HTTPStatus.OK, {"token": {
                "token": "tmsh-fixture", "timeout": 1200, "kind": "shared:authz:tokens:authtokenitemstate",
            }})
        else:
            self.send(HTTPStatus.UNAUTHORIZED)
        return True

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not self.login(payload):
            self.send(HTTPStatus.BAD_REQUEST)

    def do_DELETE(self):
        if self.path == "/mgmt/shared/authz/tokens/tmsh-fixture" and self.headers.get("X-F5-Auth-Token") == "tmsh-fixture":
            count(self.server, -1)
            self.send(HTTPStatus.OK, {"token": "tmsh-fixture", "kind": "shared:authz:tokens:authtokenitemstate"})
        else:
            self.send(HTTPStatus.BAD_REQUEST)


def count(server, change):
    """Count the login tokens that the client still has."""
    server.tokens = getattr(server, "tokens", 0) + change


def check_logouts(server):
    """Each login token is back on the device when the client ends."""
    tokens = getattr(server, "tokens", 0)
    if tokens:
        raise SystemExit(f"the client left {tokens} login tokens")


def only(requests, target):
    """One read of the target. A load can read it again, to find a change during the load."""
    return set(requests) == {target}


@contextmanager
def serve_https(handler, *, with_cert=False):
    with TemporaryDirectory() as work:
        cert = Path(work) / "cert.pem"
        key = Path(work) / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec",
                        "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
                        "-keyout", key, "-out", cert],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(cert, key)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            server.socket = context.wrap_socket(server.socket, server_side=True)
            thread = Thread(target=server.serve_forever)
            thread.start()
            try:
                yield (server.server_port, cert) if with_cert else server.server_port
            finally:
                server.shutdown()
                thread.join()
        check_logouts(server)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", action="store_true", help="check the native example output including HEAD")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    requests = []
    with serve_https(partial(TokenHandler, requests)) as port:
        env = dict(os.environ, BIGIP_REST_FIXTURE_PORT=str(port))
        if args.native:
            env.update(BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                       BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        output = subprocess.run(command, env=env, check=True, timeout=180,
                                stdout=subprocess.PIPE if args.native else None)
        if args.native:
            check_native_output(output.stdout)
    verbs = ("GET", "OPTIONS", "HEAD") if args.native else ("GET", "OPTIONS")
    expected = {(verb, path) for verb in verbs for path in (COLLECTION, INSTANCE)}
    if set(requests) != expected or len(requests) != len(expected):
        raise SystemExit(f"unexpected fixture exchange: {requests}")


if __name__ == "__main__":
    main()
