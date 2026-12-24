# SPDX-License-Identifier: MIT

"""Read the description of a pool through tmsh, and change it.

The program changes the running configuration, and does not save it. Set BIGIP_HOST,
BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS, then run:

    python tmsh_change.py /Common/web "Web service"
"""

import argparse
import os
import sys

from bigip_control import Connection, Providers, TmshDriver
from bigip_control.driver.tmsh import ChangeError, Command, Mode, Output, Query, Verb, Writer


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


if __name__ == "__main__":
    main()
