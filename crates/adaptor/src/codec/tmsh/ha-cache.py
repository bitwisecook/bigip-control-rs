# Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read cache headers without returning the configuration payloads."""

import base64
import json
import subprocess
import sys
import xml.etree.ElementTree as ET


def revision(entry):
    if entry is None:
        return None
    timestamp = int(entry.findtext("timestamp"))
    commit = int(entry.findtext("id"))
    if timestamp == 0 and commit == 0:
        return None
    originator = entry.findtext("originator")
    if originator and not originator.startswith("/"):
        originator = "/Common/" + originator
    return dict(timestamp=timestamp, id=commit, originator=originator)


def inspect():
    with open("/dev/null", "wb") as diagnostics:
        argument = base64.b64decode(sys.argv[1])
        command = subprocess.Popen(
            ["/usr/bin/timeout", "10", "/usr/bin/tmsh", "-q", "-c", argument],
            stdout=subprocess.PIPE,
            stderr=diagnostics,
        )
        limit = 8 * 1024 * 1024
        data = command.stdout.read(limit + 1)
        if len(data) > limit:
            command.kill()
            command.wait()
            raise SystemExit(1)
        if command.wait() != 0:
            raise SystemExit(1)

    start = data.index(b"<devicegroup ")
    end = data.index(b"</devicegroup>", start) + len(b"</devicegroup>")
    if b"<devicegroup " in data[end:]:
        raise SystemExit(1)
    root = ET.fromstring(data[start:end])
    name = root.attrib["name"]
    if not name.startswith("/"):
        name = "/Common/" + name
    transactions = []
    for entry in root.findall("transaction"):
        transactions.append(dict(
            previous=revision(entry.find("baseline_commit_id")),
            pending=revision(entry.find("commit_id")),
        ))
    return dict(group=name, messages=len(root.findall("message")), transactions=transactions)


try:
    print(json.dumps(inspect()))
except Exception:
    # Parser errors can include the protected configuration, so keep them local.
    raise SystemExit(1)
