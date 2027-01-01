# SPDX-License-Identifier: MIT

"""Run an installed native TLS probe test against a private loopback listener."""

from functools import partial
from hashlib import sha256
import json
import os
from pathlib import Path
import ssl
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_private_ca import Recorder, authority, serve


class ProbeRecorder(Recorder):
    """The probe can close after its handshake while the server is reading."""

    def handle(self):
        try:
            super().handle()
        except ConnectionResetError:
            pass


def check(command, *, keep_path=False, serving=False, portable=False):
    requests, names = [], []
    with TemporaryDirectory() as work:
        folder = Path(work)
        ours, other = authority(folder, "probe trust root"), authority(folder, "other root")
        with serve(folder, ours, partial(ProbeRecorder, requests),
                   sni_callback=lambda _socket, name, _context: names.append(name)) as port:
            leaf = ssl.PEM_cert_to_DER_cert((folder / "site.pem").read_text())
            root = ssl.PEM_cert_to_DER_cert(ours[0].read_text())
            trust = sha256(sha256(root).digest())
            args = [*command, f"127.0.0.1:{port}", ours[0].read_text(), other[0].read_text()]
            if portable:
                args.extend((trust.hexdigest(), sha256(leaf).hexdigest()))
            run = subprocess.run(
                args, env=os.environ.copy() if keep_path else dict(os.environ, PATH=""),
                capture_output=True, timeout=30, check=False,
            )
            if run.returncode:
                raise RuntimeError(f"Native TLS probe test exited {run.returncode}: {run.stderr!r}")
            if portable:
                receipts = json.loads(run.stdout)
                if [receipt["target"]["sni"] for receipt in receipts] != ["send", "omit"]:
                    raise RuntimeError("The installed collector lost TLS selector evidence")
                for receipt in receipts:
                    if receipt["trustRootsSHA256"] != trust.hexdigest() or bytes.fromhex(receipt["leafDER"]) != leaf:
                        raise RuntimeError("Portable TLS receipt disagrees with the fixture roots or leaf")
                expected_names = ["localhost", None, "localhost"]
            elif serving:
                expected = f"{trust.hexdigest()}\n{sha256(leaf).hexdigest()}\n".encode()
                expected_names = ["localhost", None, "localhost", None, None]
            else:
                expected = trust.digest() + leaf
                expected_names = ["localhost", None, None, None]
            if not portable and run.stdout != expected:
                raise RuntimeError("The installed collector returned different trust or leaf evidence")
            if names != expected_names or requests:
                raise RuntimeError(f"Unexpected TLS connections or HTTP requests: {names!r}, {requests!r}")
    if portable:
        print("Native TLS receipts: exact leaf and roots, named and default sockets, zero HTTP requests")
    elif serving:
        print("Native TLS rollout receipts: exact leaf and roots, matched and held coverage, zero HTTP requests")
    else:
        print("Native TLS probe: exact leaf, named and default handshakes, two trust refusals, zero HTTP requests")


if __name__ == "__main__":
    command = sys.argv[1:]
    keep_path = command[:1] == ["--keep-path"]
    if keep_path:
        command = command[1:]
    serving = command[:1] == ["--serving"]
    if serving:
        command = command[1:]
    portable = command[:1] == ["--portable"]
    if portable:
        command = command[1:]
    if not command:
        raise SystemExit("Supply the test executable")
    check(command, keep_path=keep_path, serving=serving, portable=portable)
