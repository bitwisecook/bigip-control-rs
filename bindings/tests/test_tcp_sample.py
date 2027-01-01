# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Exercise installed exact TCP bindings against one protected tmsh fixture."""

from collections import deque
from functools import partial
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_private_ca import authority, serve
from test_tmsh_change import Device, STATUS


MEMBER = ("list /cm device recursive self-device base-mac", """cm device /Common/local {
    base-mac 02:00:00:00:00:01
    self-device true
}""")
VERSION = ("show sys version", "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n")
IDENTITY = [MEMBER, VERSION]
GROUP = "/Common/floating"
LOCAL = "/Common/traffic-group-local-only"
OWNER = (f"cd / ; show cm traffic-group {GROUP} field-fmt", "\n".join(
    f"cm traffic-group {GROUP}:{name} {{\n traffic-group {GROUP}\n device-name {name}\n failover-state {state}\n}}"
    for name, state in [("/Common/local", "active"), ("/Common/peer", "standby")]
))
VIRTUAL = ("cd / ; list ltm virtual /Common/listener destination ip-protocol mask", """ltm virtual /Common/listener {
 destination /Common/192.0.2.2:443
 ip-protocol tcp
 mask 255.255.255.255
}""")
PARTITION = ("cd / ; list auth partition Common default-route-domain",
             "auth partition Common {\n default-route-domain 0\n}")
QUERY = ("show sys connection cs-client-addr 192.0.2.1%0 cs-client-port 51000 "
         "cs-server-addr 192.0.2.2%0 cs-server-port 443 protocol tcp")
ROW = "192.0.2.1:51000 192.0.2.2:443 any6.any 198.51.100.20:8443 tcp 6 (tmm: 1) none"
TRANSLATED = ROW.replace("any6.any", "198.51.100.10%0:62000")


def address(group):
    return ("cd / ; list ltm virtual-address /Common/192.0.2.2 address mask spanning traffic-group",
            "ltm virtual-address /Common/192.0.2.2 {\n address 192.0.2.2\n mask 255.255.255.255\n"
            f" spanning disabled\n traffic-group {group}\n}}")


def sample(*rows):
    return QUERY, "\n".join(["Sys::Connections", *rows, f"Total records returned: {len(rows)}"])


def check(command, *, keep_path=False):
    local_binding = [VIRTUAL, address(LOCAL), PARTITION]
    floating_binding = [VIRTUAL, address(GROUP), PARTITION, OWNER]
    expected = [
        *IDENTITY, sample(), *IDENTITY,
        *IDENTITY, OWNER, sample(ROW, TRANSLATED), OWNER, *IDENTITY,
        *IDENTITY, *local_binding, sample(ROW), *local_binding, *IDENTITY,
        *IDENTITY, *floating_binding, sample(TRANSLATED), *floating_binding, *IDENTITY,
        *IDENTITY, *local_binding, sample(ROW), VIRTUAL, address(GROUP),
    ]
    pending = deque(expected)
    requests = []

    def answer(command):
        if not pending or pending[0][0] != command:
            return f"unexpected command\n{STATUS}1\n"
        _, body = pending.popleft()
        return f"{body}\n{STATUS}0\n"

    with TemporaryDirectory() as work:
        folder = Path(work)
        issuer = authority(folder, "TCP sample fixture CA")
        with serve(folder, issuer, partial(Device, answer, requests)) as port:
            result = subprocess.run(
                # Keep the interpreter's venv path while running with an empty PATH.
                [Path(command[0]).absolute(), *command[1:], f"localhost:{port}", issuer[0]],
                env=None if keep_path else {**os.environ, "PATH": ""},
                capture_output=True, text=True, timeout=30, check=False,
            )
    assert (result.returncode, result.stdout, result.stderr) == (0, "TCP evidence verified\n", ""), result
    sent = [command for command, _ in expected]
    assert requests == sent, (requests, sent, result.stderr)
    assert not pending
    print(f"{Path(command[-1]).name}: {len(sent)} protected native reads verified")


if __name__ == "__main__":
    command = sys.argv[1:]
    keep_path = command[:1] == ["--keep-path"]
    check(command[1:] if keep_path else command, keep_path=keep_path)
