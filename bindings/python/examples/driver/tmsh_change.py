# SPDX-License-Identifier: MIT

"""Read the description of a pool through tmsh, and change it.

The program changes the running configuration, and does not save it. Set BIGIP_HOST,
BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS, then run:

    python tmsh_change.py /Common/web "Web service"
    python tmsh_change.py --fixture
"""

import argparse
from base64 import b64decode
import json
import re
import os
import sys

from bigip_control import Connection, Providers, TmshDriver
from bigip_control.driver.rest import Response
from bigip_control.driver.tmsh import (
    Action, ChangeError, Command, Delivery, Entry, Mode, Output, Query, Verb, Writer, read,
)
from bigip_control.transport import Exchange


def open_writer() -> Writer:
    host, username, password = (os.environ[f"BIGIP_{name}"] for name in ("HOST", "USERNAME", "PASSWORD"))
    # Select how the tmsh commands go to the device.
    if os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
        # Send them through the HTTPS connection of iControl REST.
        verify = host != "127.0.0.1" or os.environ.get("BIGIP_REST_TEST_INSECURE") != "1"
        port = int(os.environ.get("BIGIP_REST_PORT", "443"))
        authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
        https = Connection.https(authority, username, verify_tls=verify, ca_file=os.environ.get("BIGIP_CA_FILE"))
        connection = Connection.shell_over_rest(https)
    else:
        # Send them through SSH. The known-hosts file proves the identity of the device.
        port = int(os.environ.get("BIGIP_SSH_PORT", "22"))
        authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
        connection = Connection.ssh(authority, username, os.environ["BIGIP_KNOWN_HOSTS"])
    # The library asks for the password only when it logs in.
    return Writer(TmshDriver(connection), providers=Providers(credentials=lambda authority, account: password))


def show(pool: str, output: Output) -> None:
    # The library parses the answer of tmsh into entries with settings.
    for entry in output.entries or ():
        print(f"{pool} has description {dict(entry.settings)['description']}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Change the description of a pool through tmsh")
    parser.add_argument("pool")
    parser.add_argument("description")
    args = parser.parse_args()

    writer = open_writer()
    # Read the pool before the change.
    query = Query("ltm pool", args.pool)
    show(args.pool, writer.read(query))
    # Make the command. The library puts quotation marks around the description if it needs them.
    change = Command(Verb.MODIFY, "ltm pool", args.pool, arguments=["description", args.description])
    try:
        # Let the device find the errors first. This step changes nothing.
        writer.transaction([change], Mode.VALIDATE)
        # Send the command again, and change the pool.
        writer.run(change)
    # The error tells if the command went to the device.
    except ChangeError as error:
        sys.exit(f"{error.delivery.value}: {error}")
    # Read the pool again, and show the new description.
    show(args.pool, writer.read(query))


class FixtureShell(Exchange):
    """Reply to the example's commands in memory without running a shell."""

    def __init__(self):
        self.description = "Old"
        self.commands = []

    def send(self, request):
        if request.target == "/mgmt/tm/sys/version":
            answer = {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
            }}}}}
        elif request.target == "/mgmt/tm/cm/device":
            answer = {"items": [{"selfDevice": True, "machineId": "fixture"}]}
        else:
            assert request.method == "POST" and request.target == "/mgmt/tm/util/bash"
            command = json.loads(request.content)["utilCmdArgs"]
            self.commands.append(command)
            if "list ltm pool /P/checkout all-properties" in command:
                reply = f"ltm pool /P/checkout {{\n    description {self.description}\n}}\n"
            elif encoded := re.search(r"printf %s '([A-Za-z0-9+/=]+)' \| base64 -d", command):
                draft = b64decode(encoded[1], validate=True).decode()
                assert draft.splitlines() == [
                    "create cli transaction",
                    'modify ltm pool /P/checkout description "Checkout pool"',
                    "submit cli transaction validate-only",
                ]
                reply = "Validated\n"
            else:
                assert "modify ltm pool /P/checkout description" in command and "Checkout pool" in command
                self.description = '"Checkout pool"'
                reply = "Updated\n"
            answer = {"kind": "tm:util:bash:runstate", "command": "run",
                      "commandResult": f"{reply}\n__bigip_shell_status=0\n"}
        return Response(200, (), json.dumps(answer).encode())


def description(output: Output) -> str:
    assert output.entries is not None
    entry: Entry = output.entries[0]
    assert entry.name == "/P/checkout"
    return dict(entry.settings)["description"]


def run_fixture():
    shell = FixtureShell()
    driver = TmshDriver(Connection.shell_over_rest(Connection.exchange(shell)))
    writer = Writer(driver)
    query = Query("ltm pool", "/P/checkout", action=Action.LIST)
    before = description(read(driver, query))
    print(f"Before: {before}")

    change = Command(Verb.MODIFY, "ltm pool", "/P/checkout", arguments=["description", "Checkout pool"])
    writer.transaction([change], Mode.VALIDATE)
    assert description(writer.read(query)) == before
    print("Validated: description unchanged")

    writer.run(change)
    updated = description(writer.read(query))
    assert updated.strip('"') == "Checkout pool"
    print(f"After: {updated}")

    commands = list(shell.commands)
    try:
        writer.transaction([], Mode.APPLY)
    except ChangeError as error:
        assert error.delivery is Delivery.NOT_SENT
        print(f"Refused: {error.delivery.value}")
    else:
        raise AssertionError("An empty transaction must be refused")
    assert shell.commands == commands


if __name__ == "__main__":
    if sys.argv[1:] == ["--fixture"]:
        run_fixture()
    else:
        main()
