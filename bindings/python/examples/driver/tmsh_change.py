# SPDX-License-Identifier: MIT

"""Read the description of a pool through tmsh, and change it."""

import argparse
import os
import sys

from bigip_control import Connection, Providers, TmshDriver
from bigip_control.driver.tmsh import ChangeError, Command, Mode, Output, Query, Verb, Writer


def open_writer() -> Writer:
    host, username, password = (os.environ[f"BIGIP_{name}"] for name in ("HOST", "USERNAME", "PASSWORD"))
    if os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
        verify = host != "127.0.0.1" or os.environ.get("BIGIP_REST_TEST_INSECURE") != "1"
        port = int(os.environ.get("BIGIP_REST_PORT", "443"))
        authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
        https = Connection.https(authority, username, verify_tls=verify, ca_file=os.environ.get("BIGIP_CA_FILE"))
        connection = Connection.shell_over_rest(https)
    else:
        port = int(os.environ.get("BIGIP_SSH_PORT", "22"))
        authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
        connection = Connection.ssh(authority, username, os.environ["BIGIP_KNOWN_HOSTS"])
    return Writer(TmshDriver(connection), providers=Providers(credentials=lambda authority, account: password))


def show(pool: str, output: Output) -> None:
    for entry in output.entries or ():
        print(f"{pool} has description {dict(entry.settings)['description']}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pool")
    parser.add_argument("description")
    args = parser.parse_args()

    writer = open_writer()
    query = Query("ltm pool", args.pool)
    show(args.pool, writer.read(query))
    change = Command(Verb.MODIFY, "ltm pool", args.pool, arguments=["description", args.description])
    try:
        writer.transaction([change], Mode.VALIDATE)  # the device finds the errors, and changes nothing
        writer.run(change)
    except ChangeError as error:
        sys.exit(f"{error.delivery.value}: {error}")
    show(args.pool, writer.read(query))


if __name__ == "__main__":
    main()
