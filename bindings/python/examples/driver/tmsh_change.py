# SPDX-License-Identifier: MIT

"""Read the description of a pool through tmsh, and change it."""

import argparse
import os
import sys

from bigip_control.adaptor import Adaptor
from bigip_control.transport import SSH, TMSH, IControlRest
from bigip_control.driver.tmsh import ChangeError, Command, Mode, Output, Query, Verb, Writer


def open_driver() -> TMSH:
    host, username, password = (os.environ[f"BIGIP_{name}"] for name in ("HOST", "USERNAME", "PASSWORD"))
    if os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
        verify = host != "127.0.0.1" or os.environ.get("BIGIP_REST_TEST_INSECURE") != "1"
        port = int(os.environ.get("BIGIP_REST_PORT", "443"))
        return TMSH(IControlRest(host, username, password, port, verify))
    return TMSH(SSH(host, username, password, os.environ["BIGIP_KNOWN_HOSTS"], int(os.environ.get("BIGIP_SSH_PORT", "22"))))


def show(pool: str, output: Output) -> None:
    for entry in output.entries or ():
        print(f"{pool} has description {dict(entry.settings)['description']}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pool")
    parser.add_argument("description")
    args = parser.parse_args()

    driver = open_driver()
    query = Query("ltm pool", args.pool)
    show(args.pool, Adaptor(driver=driver).tmsh(query))
    change = Command(Verb.MODIFY, "ltm pool", args.pool, arguments=["description", args.description])
    writer = Writer(driver)
    try:
        writer.transaction([change], Mode.VALIDATE)  # the device finds the errors, and changes nothing
        writer.run(change)
    except ChangeError as error:
        sys.exit(f"{error.delivery.value}: {error}")
    show(args.pool, writer.read(query))


if __name__ == "__main__":
    main()
