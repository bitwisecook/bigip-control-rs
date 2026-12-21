# SPDX-License-Identifier: MIT

"""Preview or commit a protected field update through a checked transaction."""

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
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("component", help="Catalogue component, such as ltm/monitor/http")
    parser.add_argument("path")
    parser.add_argument("field")
    parser.add_argument("secret")
    parser.add_argument("--apply", action="store_true", help="Accept and commit the protected field update")
    args = parser.parse_args()
    host = environ["BIGIP_HOST"]
    port = environ.get("BIGIP_REST_PORT", "443")
    authority = f"[{host}]:{port}" if ":" in host else f"{host}:{port}"
    connection = Connection.https(authority, environ["BIGIP_USERNAME"])
    resolver = ChainSecretResolver(
        EnvSecretResolver("SHOP_"),
        DirectorySecretResolver(environ["SECRETS_DIRECTORY"]),
    )
    providers = Providers.journal(environ["BIGIP_JOURNAL"]).secrets(resolver).credentials(
        lambda authority, account: environ["BIGIP_PASSWORD"]
    )
    try:
        device = Adaptor.open({authority: RestDriver(connection)}, providers=providers).device(authority)
        tx = device.transaction()
        tx.secret(device.key(args.component, args.path), [args.field], SecretToken(args.secret))
        tx.load()
        print(json.dumps(tx.preview().as_dict(), indent=2))
        if args.apply:
            tx.accept_irreversible()
            print("committed" if tx.commit().committed else "unchanged")
    except BigipError as error:
        sys.exit(f"{error.code}: {error}")


if __name__ == "__main__":
    main()
