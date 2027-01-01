# SPDX-License-Identifier: MIT

"""An example trusts only the private certificate authority of BIGIP_CA_FILE, and sends nothing without trust.

Give the command of the inspect_rest example. A binding that takes the authorities in place of the setting that
turns verification off cannot combine them: use --typed for it.
"""

import argparse
from contextlib import contextmanager
from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import ssl
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread

from test_rest_fixture import COLLECTION, TokenHandler, check_logouts

UNKNOWN = "is not trusted: no trusted certificate authority signed it"
WRONG_NAME = "is not trusted: certificate not valid for name"


class Recorder(TokenHandler):
    """Keep each request, the login too."""

    def log_request(self, code="-", size="-"):
        self.requests.append(self.requestline)


def openssl(*arguments):
    subprocess.run(["openssl", *arguments], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def authority(folder, name):
    certificate, key = folder / f"{name}.pem", folder / f"{name}.key"
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1",
            "-subj", f"/CN={name}", "-keyout", key, "-out", certificate)
    return certificate, key


@contextmanager
def serve(folder, issuer, handler, *, sni_callback=None):
    """A server with a certificate of the issuer, for the name localhost only."""
    key, request, names, certificate = (folder / name for name in ("site.key", "site.csr", "site.ext", "site.pem"))
    names.write_text("subjectAltName=DNS:localhost\n")
    openssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
            "-subj", "/CN=localhost", "-keyout", key, "-out", request)
    openssl("x509", "-req", "-in", request, "-CA", issuer[0], "-CAkey", issuer[1], "-set_serial", "2", "-days", "1",
            "-extfile", names, "-out", certificate)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(certificate, key)
    if sni_callback is not None:
        context.set_servername_callback(sni_callback)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        server.socket = context.wrap_socket(server.socket, server_side=True)
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            yield server.server_port
        finally:
            server.shutdown()
            thread.join()
    check_logouts(server)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--typed", action="store_true", help="the binding cannot combine the authorities with no TLS")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the example command")
    requests = []
    with TemporaryDirectory() as work:
        folder = Path(work)
        ours, other = authority(folder, "ours"), authority(folder, "other")
        empty, text = folder / "empty.pem", folder / "text.pem"
        empty.write_text("")
        text.write_text("private-text")
        with serve(folder, ours, partial(Recorder, requests)) as port:
            def run(host, ca, insecure="0"):
                env = dict(os.environ, BIGIP_HOST=host, BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                           BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE=insecure)
                env.pop("BIGIP_CA_FILE", None)
                if ca:
                    env["BIGIP_CA_FILE"] = str(ca)
                return subprocess.run([*command, "OPTIONS", COLLECTION], env=env, capture_output=True, text=True, timeout=60)

            accepted = run("localhost", ours[0])
            if accepted.returncode or not accepted.stdout.startswith("HTTP 204"):
                raise SystemExit(f"the private authority was refused: {accepted}")
            answered = len(requests)
            missing = folder / "missing.pem"
            refusals = {
                "another authority": (("localhost", other[0]), UNKNOWN),
                "the public authorities": (("localhost", None), UNKNOWN),
                "another name": (("127.0.0.1", ours[0]), WRONG_NAME),
                "a missing file": (("localhost", missing), f"{missing} cannot be read"),
                "an empty file": (("localhost", empty), f"{empty} has no PEM certificate"),
                "a file with no certificate": (("localhost", text), f"{text} has no PEM certificate"),
                "no verification": (("127.0.0.1", ours[0], "1"),
                                    WRONG_NAME if args.typed else "need verification, which is turned off"),
            }
            for name, (arguments, message) in refusals.items():
                refused = run(*arguments)
                if refused.returncode == 0 or message not in refused.stderr or text.read_text() in refused.stderr:
                    raise SystemExit(f"{name}: expected {message!r}, got {refused}")
            if len(requests) != answered:
                raise SystemExit(f"a refused connection sent a request: {requests[answered:]}")
    print(f"HTTPS fixture: one private authority accepted, {len(refusals)} connections refused before a request")


if __name__ == "__main__":
    main()
