# SPDX-License-Identifier: MIT

"""Verify native evidence using a private loopback HTTPS authority."""

from functools import partial
from hashlib import sha256
import os
from pathlib import Path
import ssl
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_private_ca import authority, serve
from test_tls_handshake import ProbeRecorder


class Probe(ProbeRecorder):
    protocol_version = "HTTP/1.1"

    def log_request(self, code="-", size="-"):
        self.requests.append((self.requestline, self.headers["Host"]))

    def do_HEAD(self):
        self.send_response(302)
        self.send_header("Location", "/unwanted")
        self.send_header("Set-Cookie", "fixture=1")
        self.send_header("Server-Timing", "backend;dur=2")
        self.send_header("Content-Length", "0")
        self.end_headers()


def check(command, *, keep_path=False):
    requests, names = [], []
    with TemporaryDirectory() as work:
        folder = Path(work)
        issuer = authority(folder, "HTTP probe trust root")
        with serve(folder, issuer, partial(Probe, requests),
                   sni_callback=lambda _socket, name, _context: names.append(name)) as port:
            run = subprocess.run(
                [*command, f"127.0.0.1:{port}", issuer[0].read_text()],
                env=os.environ if keep_path else dict(os.environ, PATH=""),
                capture_output=True, timeout=30, check=False,
            )
            if run.returncode:
                raise RuntimeError(f"Native HTTP probe test exited {run.returncode}: {run.stderr!r}")
            leaf = ssl.PEM_cert_to_DER_cert((folder / "site.pem").read_text())
            root = ssl.PEM_cert_to_DER_cert(issuer[0].read_text())
            if run.stdout != sha256(leaf).digest() + sha256(sha256(root).digest()).digest():
                raise RuntimeError("The installed collector returned different trust or leaf evidence")
            if names != ["localhost", "localhost", "other.test"]:
                raise RuntimeError(f"Unexpected serving connections: {names!r}")
            if requests != [("HEAD /health?view=short HTTP/1.1", "service.test")]:
                raise RuntimeError(f"Unexpected HTTP requests: {requests!r}")
    print("Native HTTP probe: exact TLS identity, pinned peer, owned headers, and no redirect")


if __name__ == "__main__":
    command = sys.argv[1:]
    keep_path = command[:1] == ["--keep-path"]
    if keep_path:
        command = command[1:]
    if not command:
        raise SystemExit("Supply the test executable")
    check(command, keep_path=keep_path)
