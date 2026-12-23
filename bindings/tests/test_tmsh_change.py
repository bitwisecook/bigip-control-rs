# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Each language sends the same tmsh requests through its own types, and the example changes one pool."""

import argparse
from base64 import b64decode
from difflib import unified_diff
from functools import partial
from http import HTTPStatus
import json
import os
import re
import subprocess

from test_rest_fixture import TokenHandler, serve_https

STATUS = "__bigip_shell_status="
POOL = "[api-status-warning] ltm/pool is deprecated\n" \
       "ltm pool web {\n    load-balancing-mode round-robin\n    members none\n}\n"
STANZA = "ltm data-group internal /Common/a {\n    type string\n}\n"
VERBS = ("cp", "create", "delete", "generate", "install", "load", "modify", "mv", "publish", "reset-stats", "restart",
         "revoke", "run", "save", "send-mail", "start", "stop", "uninstall")
MEMBERS = "modify ltm pool /Common/web members add { 192.0.2.1:80 { description \"two words\" } }"
EDITED = POOL.split("\n", 1)[1] + "# edited\n"

# The requests of the test program in each language, in their order.
CASES = (
    "list ltm pool /Common/web all-properties",
    "show ltm pool \"/Common/w*\" raw field-fmt members",
    "cd /Common; list ltm pool recursive",
    "help ltm pool",
    "list sys nothing a all-properties",
    "list ltm pool /Common/web all-properties",
    *(f"{verb} ltm pool a" for verb in VERBS),
    "reboot",
    "shutdown",
    "show sys connection save-to-file connections",
    "cd /Common; delete ltm pool w*",
    MEMBERS,
    f"create cli transaction\n{MEMBERS}\nsubmit cli transaction validate-only",
    # The lines go first without the `submit`.
    f"create cli transaction\n{MEMBERS}",
    f"create cli transaction\n{MEMBERS}\nsubmit cli transaction",
    f"merge {STANZA}",
    f"merge verify {STANZA}",
    "list ltm pool /Common/web",
    "list ltm pool /Common/web",
    f"merge {EDITED}",
    "save sys config",
    "run util ping",
)


def decode(arguments):
    """Returns the tmsh command, or the text that the shell gives to tmsh."""
    script = arguments.removeprefix('-c "').removesuffix('"').replace('\\"', '"').replace("\\\\", "\\")
    command = script.removeprefix("( ").rsplit(" ) 2>&1; printf", 1)[0]
    if found := re.match(r"printf %s '([^']*)' \| base64 -d \| ", command):
        text = b64decode(found.group(1)).decode().removeprefix("cd /\n")
        if merged := re.match(r"load sys config merge from-terminal( verify)?\n", text):
            return ("merge verify " if merged.group(1) else "merge ") + text[merged.end():]
        return text.rstrip("\n")
    command = re.sub(r"^tmsh (-q )?", "", command)
    if command.startswith("-c '"):
        return re.sub(r'"', "", command[4:-1])
    return re.sub(r"'([^']*)'", r"\1", command)


class Device(TokenHandler):
    def __init__(self, answer, requests, *args):
        self.answer = answer
        super().__init__(requests, *args)

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.login(payload):
            return
        if not self.authenticated() or self.path != "/mgmt/tm/util/bash" or payload.get("command") != "run":
            self.requests.append("unexpected POST")
            self.send(HTTPStatus.BAD_REQUEST)
            return
        command = decode(payload["utilCmdArgs"])
        self.requests.append(command)
        self.send(HTTPStatus.OK, {"kind": "tm:util:bash:runstate", "command": "run", "commandResult": self.answer(command)})


def answer_case(command):
    if command == "run util ping":
        return "half an answer"
    if command == "save sys config" or "sys nothing" in command:
        return f"01020036:3: The requested object was not found.\n\n{STATUS}1\n"
    if re.match(r"(cd /Common; )?(list|show) ltm pool", command):
        return f"{POOL}\n{STATUS}0\n"
    if command.startswith("create cli transaction\n"):
        return f"Command added to the current transaction\n{STATUS}0\n"
    return f"done\n{STATUS}0\n"


class Pool:
    """A pool in memory, for the example."""

    def __init__(self):
        self.description = "none"

    def __call__(self, command):
        if change := re.fullmatch(r"modify ltm pool /Common/web description (\S+)", command):
            if change.group(1) == "refused":
                return f"01070734:3: Configuration error.\n\n{STATUS}1\n"
            self.description = change.group(1)
        elif command == "list ltm pool /Common/web all-properties":
            return f"ltm pool web {{\n    description {self.description}\n}}\n\n{STATUS}0\n"
        return f"\n{STATUS}0\n"


def run(command, answer, *arguments):
    requests = []
    with serve_https(partial(Device, answer, requests)) as port:
        env = dict(os.environ, BIGIP_TMSH_TRANSPORT="rest", BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader",
                   BIGIP_PASSWORD="fixture", BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1", BIGIP_TMSH_CHANGE_TEST="1",
                   NODE_NO_WARNINGS="1")  # Node.js warns about the certificate of the fixture
        result = subprocess.run([*command, *arguments], env=env, capture_output=True, encoding="utf-8", timeout=180,
                                check=False)
    assert "hunter2" not in result.stdout + result.stderr, "the program printed a secret"
    return result, requests


def check_cases(command):
    result, requests = run(command, answer_case)
    assert result.returncode == 0, f"{result.stdout}\n{result.stderr}"
    difference = "\n".join(unified_diff(CASES, requests, "expected", "sent", lineterm=""))
    assert not difference, difference
    print(f"tmsh: the device got all {len(CASES)} requests")


def check_example(command):
    result, requests = run(command, Pool(), "/Common/web", "maintained")
    assert (result.returncode, result.stdout) == (
        0, "/Common/web has description none\n/Common/web has description maintained\n"), result
    read, change = "list ltm pool /Common/web all-properties", "modify ltm pool /Common/web description maintained"
    assert requests == [
        read, f"create cli transaction\n{change}\nsubmit cli transaction validate-only", change, read], requests
    result, _ = run(command, Pool(), "/Common/web", "refused")
    assert result.returncode == 1 and "01070734:3" in result.stderr, result
    assert result.stderr.lower().startswith("answered: "), result
    print("tmsh: the example read and changed the pool")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--example", action="store_true", help="check the example, and not the test program")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the client command")
    (check_example if args.example else check_cases)(command)


if __name__ == "__main__":
    main()
