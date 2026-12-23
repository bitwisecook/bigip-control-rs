# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Commit one secret field through an exchange of the program, for bindings/tests/test_write_secret.py."""

from base64 import b64encode
from http.client import HTTPSConnection
from os import environ
from pathlib import Path
import ssl
import sys

from bigip_control import Adaptor, BigipError, Connection, Providers, RestDriver
from bigip_control.secret import ChainSecretResolver, EnvSecretResolver, SecretLookup, SecretToken
from bigip_control.transport import Exchange, Request, Response


class Client(Exchange):
    """HTTPS of the standard library, with the account of the program."""

    verifies_tls = True

    def __init__(self, host: str, port: int) -> None:
        self.address = host, port
        self.context = ssl.create_default_context(cafile=environ["BIGIP_CA_FILE"])
        account = f"{environ['BIGIP_USERNAME']}:{environ['BIGIP_PASSWORD']}"
        self.authorization = "Basic " + b64encode(account.encode()).decode()

    def send(self, request: Request) -> Response:
        client = HTTPSConnection(*self.address, timeout=30, context=self.context)
        try:
            headers = {**dict(request.headers), "Authorization": self.authorization}
            client.request(request.method, request.target, request.content, headers)
            reply = client.getresponse()
            return Response(reply.status, tuple(reply.getheaders()), reply.read())
        finally:
            client.close()


class Files:
    """A resolver of the program: one file for each secret."""

    def resolve(self, lookup: SecretLookup) -> bytes | None:
        path = Path(environ["SECRETS_DIRECTORY"], lookup.location)
        return path.read_bytes() if path.is_file() else None


def main() -> None:
    component, path, field, secret = sys.argv[1:]
    client = Client(environ["BIGIP_HOST"], int(environ["BIGIP_REST_PORT"]))
    connection = Connection.exchange(client).with_account(environ["BIGIP_USERNAME"])
    providers = Providers.journal(environ["BIGIP_JOURNAL"]).secrets(
        ChainSecretResolver(EnvSecretResolver("SHOP_"), Files())
    )
    try:
        device = Adaptor.open({"site": RestDriver(connection)}, providers=providers).device("site")
        tx = device.transaction()
        tx.secret(device.key(component.replace(" ", "/"), path), [field], SecretToken(secret))
        tx.accept_irreversible()
        outcome = tx.commit()
    except BigipError as error:
        sys.exit(f"{error.code}: {error}")
    print(f"{field} of {component} {path}: {'committed' if outcome.committed else 'unchanged'}")


if __name__ == "__main__":
    main()
