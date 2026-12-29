# SPDX-License-Identifier: MIT

"""Verify same-socket TLS inspection and its exact, protected TCP lookup."""

from functools import partial
from pathlib import Path
import os
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_private_ca import Recorder, authority, serve
from test_tcp_sample import MEMBER, VERSION
from test_tmsh_change import Device, STATUS


class Application(Recorder):
    protocol_version = "HTTP/1.1"

    def __init__(self, peers, closed, *args):
        self.peers = peers
        self.closed = closed
        self.inspected = False
        super().__init__([], *args)

    def do_HEAD(self):
        if self.path != "/inspect":
            self.send_error(404)
            return
        self.inspected = True
        self.peers.append((self.client_address, self.connection.getsockname()))
        self.send_response(204)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def handle(self):
        try:
            super().handle()
        except ConnectionResetError:
            pass
        finally:
            if self.inspected:
                self.closed.append(self.client_address)


def check(command, *, keep_path=False):
    names, peers, closed, requests = [], [], [], []
    expected = []

    def answer(command):
        if len(peers) != 1 or closed:
            raise AssertionError("the TLS socket must be open during management readback")
        if not expected:
            (client, source_port), (listener, port) = peers[0]
            query = (f"show sys connection cs-client-addr {client}%0 cs-client-port {source_port} "
                     f"cs-server-addr {listener}%0 cs-server-port {port} protocol tcp")
            row = f"{client}:{source_port} {listener}:{port} any6.any 198.51.100.20:8443 tcp 6 (tmm: 1) none"
            expected.extend([MEMBER, VERSION, (query, f"Sys::Connections\n{row}\nTotal records returned: 1"),
                             MEMBER, VERSION])
        index = len(requests) - 1
        if index < 0 or index >= len(expected) or command != expected[index][0]:
            return f"unexpected command\n{STATUS}1\n"
        return f"{expected[index][1]}\n{STATUS}0\n"

    with TemporaryDirectory() as work:
        folder = Path(work)
        ours, other = authority(folder, "inspection trust root"), authority(folder, "other root")
        management = folder / "management"
        management.mkdir()
        with serve(folder, ours, partial(Application, peers, closed),
                   sni_callback=lambda _socket, name, _context: names.append(name)) as port:
            with serve(management, ours, partial(Device, answer, requests)) as admin:
                result = subprocess.run(
                    [*command, f"127.0.0.1:{port}", ours[0].read_text(), other[0].read_text(),
                     f"localhost:{admin}", ours[0]],
                    env=None if keep_path else dict(os.environ, PATH=""),
                    capture_output=True, timeout=30, check=False,
                )
                assert (result.returncode, result.stdout, result.stderr) == (0, b"TLS inspection verified\n", b""), result
    assert len(peers) == 1 and closed == [peers[0][0]], (peers, closed)
    assert requests == [command for command, _ in expected] and len(requests) == 5, requests
    assert names == ["localhost", None, "wrong.example", None, None, "localhost"], names
    print("Native TLS inspection: exact open socket, same-socket HTTP, five protected reads, verified closure and typed holds")


if __name__ == "__main__":
    command = sys.argv[1:]
    keep_path = command[:1] == ["--keep-path"]
    check(command[1:] if keep_path else command, keep_path=keep_path)
