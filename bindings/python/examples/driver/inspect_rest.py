# SPDX-License-Identifier: MIT

"""Send one read-only request to a route of the catalogue, and print the native response.

The program changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python inspect_rest.py GET /mgmt/tm/ltm/pool/{id} /Common/web -- '$select=name'
"""

import argparse
import sys
from os import environ

from bigip_control import Connection, Providers, RestDriver
from bigip_control.driver.rest import Route

# The arguments after -- are the query of the request.
arguments = sys.argv[1:]
query_arguments = []
if "--" in arguments:
    separator = arguments.index("--")
    arguments, query_arguments = arguments[:separator], arguments[separator + 1:]

# The route has a name in braces for each part of the path that changes.
parser = argparse.ArgumentParser(description="Send one read-only request", epilog="After --, give each query argument as NAME=VALUE.")
parser.add_argument("method", choices=["GET", "HEAD", "OPTIONS"])
parser.add_argument("route", help="Route template of the catalogue")
parser.add_argument("keys", nargs="*", help="Value of each template segment, in order")
args = parser.parse_args(arguments)

# Make a dictionary of the query. Refuse a name that occurs two times.
query = {}
for argument in query_arguments:
    name, equals, value = argument.partition("=")
    if not name or not equals or name in query:
        parser.error("supply each query argument once as NAME=VALUE")
    query[name] = value

# Connect through HTTPS to iControl REST. The environment has the address and the account.
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
# Always verify the certificate of a real device. Only the local test server has none.
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
# The library asks for the password only when it logs in, and does not keep it.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])

# The library puts each key into the route, and escapes the characters that a URL cannot have.
route = Route(RestDriver(connection), args.route, providers=providers)
call = {"GET": route.get, "HEAD": route.head, "OPTIONS": route.options}[args.method]
reply = call(*args.keys, query=query)

# Print the response as the device sent it: the status, the headers and the body.
head = "".join([f"HTTP {reply.status}\n", *(f"{name}: {value}\n" for name, value in reply.headers), "\n"])
sys.stdout.buffer.write(head.encode() + reply.content)
