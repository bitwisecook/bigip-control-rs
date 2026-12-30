# SPDX-License-Identifier: MIT

"""Verify that installed attribution reads the exact tuple while its TLS socket remains open."""

from collections import deque
from functools import partial
from hashlib import sha256
import os
from pathlib import Path
import ssl
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Lock

from test_private_ca import authority, serve
from test_tcp_sample import GROUP, IDENTITY, LOCAL, OWNER
from test_tls_handshake import ProbeRecorder
from test_tmsh_change import Device, STATUS


def check(command, keep_path=False):
    http, names, live, requests = [], [], set(), []
    lock = Lock()
    latest = None

    class Listener(ProbeRecorder):
        def setup(self):
            super().setup()
            with lock:
                live.add(self.client_address)

        def finish(self):
            try:
                super().finish()
            finally:
                with lock:
                    live.discard(self.client_address)

    def handshake(socket, name, _context):
        nonlocal latest
        with lock:
            latest = socket.getpeername()
            names.append(name)

    with TemporaryDirectory() as work:
        folder = Path(work)
        traffic_dir, management_dir = folder / "traffic", folder / "management"
        traffic_dir.mkdir()
        management_dir.mkdir()
        traffic_ca = authority(traffic_dir, "listener fixture CA")
        management_ca = authority(management_dir, "management fixture CA")
        with serve(traffic_dir, traffic_ca, partial(Listener, http), sni_callback=handshake) as port:
            virtual = (
                "cd / ; list ltm virtual /Common/listener destination ip-protocol mask",
                f"ltm virtual /Common/listener {{\n destination /Common/addr:{port}\n"
                " ip-protocol tcp\n mask 255.255.255.255\n}",
            )
            partition = (
                "cd / ; list auth partition Common default-route-domain",
                "auth partition Common {\n default-route-domain 7\n}",
            )

            def bracket(group):
                result = [virtual, (
                    "cd / ; list ltm virtual-address /Common/addr address mask spanning traffic-group",
                    "ltm virtual-address /Common/addr {\n address 127.0.0.1\n mask 255.255.255.255\n"
                    f" spanning disabled\n traffic-group {group}\n}}",
                ), partition]
                if group == GROUP:
                    result.append(OWNER)
                return result

            pending = deque()
            for group, count in [(LOCAL, 1), (GROUP, 1), (LOCAL, 2)]:
                binding = bracket(group)
                pending.extend([*IDENTITY, *binding, (None, count), *binding, *IDENTITY])
            expected_reads = len(pending)
            successful_queries = []

            def answer(text):
                if not pending:
                    return f"unexpected command\n{STATUS}1\n"
                expected, response = pending[0]
                if expected is None:
                    with lock:
                        if latest not in live:
                            return f"the reviewed probe socket closed before attribution\n{STATUS}1\n"
                        client, source_port = latest
                    expected = (
                        f"show sys connection cs-client-addr {client}%7 cs-client-port {source_port} "
                        f"cs-server-addr 127.0.0.1%7 cs-server-port {port} protocol tcp"
                    )
                    if text != expected:
                        return f"connection query did not match the live socket\n{STATUS}1\n"
                    count = response
                    successful_queries.append(text)
                    rows = [f"{client}%7:{source_port} 127.0.0.1%7:{port} any6.any "
                            f"198.51.100.{20+i}:8443 tcp 6 (tmm: 1) none" for i in range(count)]
                    response = "\n".join(["Sys::Connections", *rows, f"Total records returned: {count}"])
                if expected != text:
                    return f"unexpected command\n{STATUS}1\n"
                pending.popleft()
                return f"{response}\n{STATUS}0\n"

            root = ssl.PEM_cert_to_DER_cert(traffic_ca[0].read_text())
            leaf = ssl.PEM_cert_to_DER_cert((traffic_dir / "site.pem").read_text())
            with serve(management_dir, management_ca, partial(Device, answer, requests)) as management_port:
                result = subprocess.run(
                    [*command, f"127.0.0.1:{port}", traffic_ca[0].read_text(), sha256(sha256(root).digest()).hexdigest(),
                     sha256(leaf).hexdigest(), f"localhost:{management_port}", str(management_ca[0])],
                    env=os.environ.copy() if keep_path else dict(os.environ, PATH=""), capture_output=True, timeout=30, check=False,
                )
    assert (result.returncode, result.stdout, result.stderr) == (0, b"TLS listener attribution verified\n", b""), result
    assert not pending and len(requests) == expected_reads, requests
    assert len(successful_queries) == 3 and not http, (successful_queries, http)
    assert names == ["localhost", None, "localhost", "localhost"], names
    print(f"TLS listener attribution: {expected_reads} protected native reads, three live tuples, zero application requests")


if __name__ == "__main__":
    args = sys.argv[1:]
    keep_path = args[:1] == ["--keep-path"]
    check(args[1:] if keep_path else args, keep_path=keep_path)
