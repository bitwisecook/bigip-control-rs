# SPDX-License-Identifier: MIT

"""Read one object of any kind, and print the fields that the source has.

The program changes nothing. For a device, set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
For SSH, set also BIGIP_KNOWN_HOSTS.

    python object.py rest ltm/pool /Common/web
"""

import argparse
from os import environ

from bigip_control import Adaptor, Connection, Providers

parser = argparse.ArgumentParser(description="Read one object of any kind")
parser.add_argument("source", help="rest, ssh, shell (tmsh over HTTPS), or the filename of a snapshot")
parser.add_argument("kind", help="Component, such as ltm/pool")
parser.add_argument("name", help="Full path of the object")
args = parser.parse_args()


def authority(port):
    # An IPv6 address must be in square brackets before the port.
    host = environ["BIGIP_HOST"]
    return f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"


def https():
    return Connection.https(
        authority(environ.get("BIGIP_REST_PORT", "443")), environ["BIGIP_USERNAME"],
        # Always verify the certificate of a real device. Only the local test server has none.
        verify_tls=not (environ["BIGIP_HOST"] == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
        ca_file=environ.get("BIGIP_CA_FILE"),
    )


# Select the connection. The library selects the driver for it.
if args.source == "rest":
    # iControl REST over HTTPS.
    connection = https()
elif args.source == "shell":
    # tmsh commands over the same HTTPS connection.
    connection = Connection.shell_over_rest(https())
elif args.source == "ssh":
    # tmsh over SSH. The known-hosts file proves the identity of the device.
    connection = Connection.ssh(
        authority(environ.get("BIGIP_SSH_PORT", "22")), environ["BIGIP_USERNAME"], environ["BIGIP_KNOWN_HOSTS"])
else:
    # An SCF, UCS or QKView file.
    connection = Connection.file(args.source)

# The library asks for the password only when it logs in. A file does not need it.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": connection}, providers).device("site")

# The kind comes from the command line, thus this program uses it as text and not as a class.
key = device.key(args.kind, args.name)
found = device.load(keys=[key]).get(key)
if found is None or found.observation is None:
    raise SystemExit(f"{args.kind} {args.name} is not available")
print(args.kind, args.name)

# The observation has each field with its catalogue name and its state.
for field, content in found.observation.fields.items():
    if content.state in ("known", "opaque"):
        # An opaque value is text that the library cannot convert to a type.
        print(field, content.value)
    elif content.state == "unread":
        # The source did not give the field. Do not read this as an empty value.
        print(f"{field} is not known")
