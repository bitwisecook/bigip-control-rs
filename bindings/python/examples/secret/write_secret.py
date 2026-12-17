# SPDX-License-Identifier: MIT

"""Writes a secret to one field of an object, and makes sure that the device encrypted it."""

from os import environ
from pathlib import Path
import sys

from bigip_control.adaptor import Adaptor
from bigip_control.transport import IControlRest
from bigip_control.secret import ChainSecretResolver, EnvSecretResolver, SecretError, SecretToken


class DirectorySecretResolver:
    """A resolver for secrets that another program, such as Vault Agent, writes to files."""

    def __init__(self, directory):
        self.directory = Path(directory)

    def resolve(self, lookup):
        path = self.directory / lookup.location
        return path.read_bytes().removesuffix(b"\n") if path.is_file() else None


component, path, field, secret = sys.argv[1:]
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    # The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
    secrets=ChainSecretResolver(EnvSecretResolver("SHOP_"), DirectorySecretResolver(environ["SECRETS_DIRECTORY"])),
)
try:
    state = Adaptor(driver=driver).write_secret(component, path, field, SecretToken(secret))
except SecretError as error:
    sys.exit(f"{error.reason.value}: {error}")
print(f"{field} of {component} {path}: {state.value}")
