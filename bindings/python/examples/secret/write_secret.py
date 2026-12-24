# SPDX-License-Identifier: MIT

"""Write a secret to a field of an object, with a checked transaction.

The program shows the change. It changes the device only with --apply. Set BIGIP_HOST,
BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL and SECRETS_DIRECTORY, then run:

    python write_secret.py ltm/monitor/http /Common/probe password checkout-probe
"""

from argparse import ArgumentParser
import json
from os import environ
from pathlib import Path
import sys

from bigip_control import Adaptor, BigipError, Connection, Providers, RestDriver
from bigip_control.secret import ChainSecretResolver, EnvSecretResolver, SecretToken


class DirectorySecretResolver:
    """A resolver for secrets that another program, such as Vault Agent, writes to files."""

    def __init__(self, directory):
        self.directory = Path(directory)

    def resolve(self, lookup):
        path = self.directory / lookup.location
        return path.read_bytes().removesuffix(b"\n") if path.is_file() else None


def main():
    parser = ArgumentParser(description="Preview or commit an update of a protected field")
    parser.add_argument("component", help="Catalogue component, such as ltm/monitor/http")
    parser.add_argument("path")
    parser.add_argument("field")
    parser.add_argument("secret")
    parser.add_argument("--apply", action="store_true", help="Accept and commit the protected field update")
    args = parser.parse_args()
    # Connect through HTTPS. A secret goes only to a device with a certificate that is correct.
    host = environ["BIGIP_HOST"]
    port = environ.get("BIGIP_REST_PORT", "443")
    authority = f"[{host}]:{port}" if ":" in host else f"{host}:{port}"
    connection = Connection.https(authority, environ["BIGIP_USERNAME"])
    # Look for the secret in the environment first, and then in the directory.
    resolver = ChainSecretResolver(
        EnvSecretResolver("SHOP_"),
        DirectorySecretResolver(environ["SECRETS_DIRECTORY"]),
    )
    # The journal records each step, so that a program can continue after a crash.
    # It contains the token, and never the secret.
    providers = Providers.journal(environ["BIGIP_JOURNAL"]).secrets(resolver).credentials(
        lambda authority, account: environ["BIGIP_PASSWORD"]
    )
    try:
        device = Adaptor.open({authority: RestDriver(connection)}, providers=providers).device(authority)
        # Put the token into the transaction. The program itself does not read the secret.
        tx = device.transaction()
        tx.secret(device.key(args.component, args.path), [args.field], SecretToken(args.secret))
        # Read the object, and show the change. The preview contains the token.
        tx.load()
        print(json.dumps(tx.preview().as_dict(), indent=2))
        if args.apply:
            # BIG-IP does not give the old secret, so the library cannot restore it.
            # Accept that before the commit.
            tx.accept_irreversible()
            print("committed" if tx.commit().committed else "unchanged")
    except BigipError as error:
        sys.exit(f"{error.code}: {error}")


if __name__ == "__main__":
    main()
