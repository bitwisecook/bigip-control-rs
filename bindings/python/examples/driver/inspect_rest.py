# SPDX-License-Identifier: MIT

"""Send one read-only request to a route of the catalogue, and print the native response."""

import argparse
import sys
from os import environ

from bigip_control import Connection, Providers, RestDriver
from bigip_control.driver.rest import Route

arguments = sys.argv[1:]
query_arguments = []
if "--" in arguments:
    separator = arguments.index("--")
    arguments, query_arguments = arguments[:separator], arguments[separator + 1:]

parser = argparse.ArgumentParser(description=__doc__, epilog="After --, give each query argument as NAME=VALUE.")
parser.add_argument("method", choices=["GET", "HEAD", "OPTIONS"])
parser.add_argument("route", help="Route template of the catalogue")
parser.add_argument("keys", nargs="*", help="Value of each template segment, in order")
args = parser.parse_args(arguments)

query = {}
for argument in query_arguments:
    name, equals, value = argument.partition("=")
    if not name or not equals or name in query:
        parser.error("supply each query argument once as NAME=VALUE")
    query[name] = value

host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])

route = Route(RestDriver(connection), args.route, providers=providers)
call = {"GET": route.get, "HEAD": route.head, "OPTIONS": route.options}[args.method]
reply = call(*args.keys, query=query)

head = "".join([f"HTTP {reply.status}\n", *(f"{name}: {value}\n" for name, value in reply.headers), "\n"])
sys.stdout.buffer.write(head.encode() + reply.content)
