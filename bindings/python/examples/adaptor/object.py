# SPDX-License-Identifier: MIT

"""Read one object of any kind, and print the fields that the source has."""

import argparse
from os import environ

from bigip_control import Adaptor, ArchiveDriver, Connection, Providers, RestDriver, TmshDriver

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("source", help="rest, ssh, shell (tmsh over HTTPS), or the filename of a snapshot")
parser.add_argument("kind", help="Component, such as ltm/pool")
parser.add_argument("name", help="Full path of the object")
args = parser.parse_args()


def authority(port):
    host = environ["BIGIP_HOST"]
    return f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"


def https():
    return Connection.https(
        authority(environ.get("BIGIP_REST_PORT", "443")), environ["BIGIP_USERNAME"],
        verify_tls=not (environ["BIGIP_HOST"] == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
        ca_file=environ.get("BIGIP_CA_FILE"),
    )


if args.source == "rest":
    driver = RestDriver(https())
elif args.source == "shell":
    driver = TmshDriver(Connection.shell_over_rest(https()))
elif args.source == "ssh":
    driver = TmshDriver(Connection.ssh(
        authority(environ.get("BIGIP_SSH_PORT", "22")), environ["BIGIP_USERNAME"], environ["BIGIP_KNOWN_HOSTS"]))
else:
    driver = ArchiveDriver(Connection.file(args.source))

providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": driver}, providers).device("site")
key = device.key(args.kind, args.name)
found = device.load(keys=[key]).get(key)
if found is None or found.presence != "present":
    raise SystemExit(f"{args.kind} {args.name} is not available")
print(args.kind, args.name)
for field, content in found.fields.items():
    if content.state in ("known", "opaque"):
        print(field, content.value)
    elif content.state == "unread":
        print(f"{field} is not known")
