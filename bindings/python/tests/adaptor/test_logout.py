# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Each token of an iControl REST login goes back to the device."""

from __future__ import annotations

import asyncio
import json
import os
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from bigip_control import Adaptor, AsyncAdaptor, Connection, Providers, RestDriver
from bigip_control.errors import BigipError

TOKENS = "/mgmt/shared/authz/tokens/"
KIND = "shared:authz:tokens:authtokenitemstate"
PROGRAM = """
import sys
from bigip_control import Adaptor, Connection, Providers, RestDriver
connection = Connection.https(sys.argv[1], "admin", verify_tls=False)
adaptor = Adaptor.open({"east": RestDriver(connection)}, Providers(credentials=lambda *_: "right"))
device = adaptor.device("east")
if sys.argv[2] == "keep":
    sys.keep = connection, adaptor, device
timeout = 0.5 if sys.argv[2] == "timeout" else None
device.load(keys=[device.key("ltm/pool", "/Common/web")], timeout=timeout)
"""


class Device(ThreadingHTTPServer):
    """A device that logs in, takes tokens back after `delay`, and refuses each read."""

    delay = 0.0
    read_delay = 0.0
    login_delay = 0.0

    def __init__(self, folder: Path) -> None:
        super().__init__(("127.0.0.1", 0), Handler)
        self.lock = threading.Lock()
        self.logins = 0
        self.valid: set[str] = set()
        cert, key = folder / "cert.pem", folder / "key.pem"
        subprocess.run(
            ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
             "-days", "1", "-subj", "/CN=localhost", "-keyout", key, "-out", cert],
            check=True, capture_output=True,
        )
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        self.socket = context.wrap_socket(self.socket, server_side=True)
        self.authority = f"127.0.0.1:{self.server_port}"

    def drivers(self) -> dict[str, RestDriver]:
        return {"east": RestDriver(Connection.https(self.authority, "admin", verify_tls=False))}


class Handler(BaseHTTPRequestHandler):
    server: Device

    def log_message(self, format: str, *args: object) -> None:
        pass

    def answer(self, status: int, body: object) -> None:
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self) -> None:
        time.sleep(self.server.read_delay)
        self.answer(500, {"code": 500, "message": "broken"})

    def do_POST(self) -> None:
        self.rfile.read(int(self.headers["Content-Length"]))
        time.sleep(self.server.login_delay)
        with self.server.lock:
            self.server.logins += 1
            token = f"T{self.server.logins}"
            self.server.valid.add(token)
        self.answer(200, {"token": {"token": token, "timeout": 1200, "kind": KIND}})

    def do_DELETE(self) -> None:
        time.sleep(self.server.delay)
        with self.server.lock:
            self.server.valid.discard(self.path.removeprefix(TOKENS))
        self.answer(200, {})


def providers() -> Providers:
    return Providers(credentials=lambda *_: "right")


class Logout(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.device = Device(Path(folder.name))
        thread = threading.Thread(target=self.device.serve_forever)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(self.device.server_close)
        self.addCleanup(self.device.shutdown)

    def test_a_with_block_leaves_no_token(self) -> None:
        kept = []
        for _ in range(10):
            drivers = self.device.drivers()
            with Adaptor.open(drivers, providers()) as adaptor:
                east = adaptor.device("east")
                with self.assertRaises(BigipError):
                    east.load(keys=[east.key("ltm/pool", "/Common/web")])
            kept.append((drivers, adaptor, east))
        self.assertEqual((self.device.logins, self.device.valid), (10, set()))

    def test_an_async_with_block_leaves_no_token(self) -> None:
        async def main() -> None:
            drivers = self.device.drivers()
            async with AsyncAdaptor.open(drivers, providers()) as adaptor:
                east = adaptor.device("east")
                with self.assertRaises(BigipError):
                    await east.load(keys=[east.key("ltm/pool", "/Common/web")])
            self.assertEqual((self.device.logins, self.device.valid), (1, set()))

        asyncio.run(main())

    def test_a_drop_does_not_wait(self) -> None:
        self.device.delay = 1
        drivers = self.device.drivers()
        adaptor = Adaptor.open(drivers, providers())
        east = adaptor.device("east")
        with self.assertRaises(BigipError):
            east.load(keys=[east.key("ltm/pool", "/Common/web")])
        start = time.monotonic()
        del drivers, adaptor, east
        self.assertLess(time.monotonic() - start, 0.5)
        end = start + 10
        while self.device.valid and time.monotonic() < end:
            time.sleep(0.05)
        self.assertEqual((self.device.logins, self.device.valid), (1, set()))

    def test_a_read_that_timed_out_keeps_no_token(self) -> None:
        self.device.read_delay = 3
        with Adaptor.open(self.device.drivers(), providers()) as adaptor:
            east = adaptor.device("east")
            with self.assertRaises(TimeoutError):
                east.load(keys=[east.key("ltm/pool", "/Common/web")], timeout=0.5)
        self.assertEqual((self.device.logins, self.device.valid), (1, set()))

    def test_the_exit_after_a_timeout_keeps_no_token(self) -> None:
        for logins, (login, read) in enumerate(((0.0, 3.0), (1.0, 0.0)), 1):
            self.device.login_delay, self.device.read_delay = login, read
            ended = subprocess.run(
                [sys.executable, "-c", PROGRAM, self.device.authority, "timeout"],
                env=dict(os.environ), capture_output=True, text=True,
            )
            self.assertEqual(ended.returncode, 1, ended.stderr)
            self.assertIn("Timeout", ended.stderr)
            self.assertEqual((self.device.logins, self.device.valid), (logins, set()))

    def test_the_exit_of_the_program_waits(self) -> None:
        self.device.delay = 0.5
        for logins, handles in enumerate(("drop", "keep"), 1):
            ended = subprocess.run(
                [sys.executable, "-c", PROGRAM, self.device.authority, handles],
                env=dict(os.environ), capture_output=True, text=True,
            )
            self.assertEqual(ended.returncode, 1, ended.stderr)
            self.assertEqual((self.device.logins, self.device.valid), (logins, set()))
            self.assertNotIn(f"T{logins}", ended.stderr)


if __name__ == "__main__":
    unittest.main()
