# SPDX-License-Identifier: MIT

import argparse
from os import environ

from bigip_control import Adaptor, Connection, Providers, RestDriver, TmshDriver
from bigip_control.model import ltm

parser = argparse.ArgumentParser(description="Read a BIG-IP virtual server's listener and links")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--tmsh", action="store_true", help="Read through tmsh over the HTTPS connection")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
verify_tls = not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1")
username = environ["BIGIP_USERNAME"]
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
https = Connection.https(authority, username, verify_tls=verify_tls, ca_file=environ.get("BIGIP_CA_FILE"))
driver = TmshDriver(Connection.shell_over_rest(https)) if args.tmsh else RestDriver(https)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": driver}, providers).device("site")

key = device.key("ltm/virtual", args.virtual)
observation = device.load(keys=[key]).get(key)
if observation is None or observation.presence != "present":
    raise SystemExit(f"{args.virtual} is not present")
virtual = ltm.Virtual(observation)
rules = virtual.rules or ()  # raises if the device gave a rule without its folder
listener = virtual.destination
domain = listener.route_domain if listener.route_domain is not None else "-"
print(listener.ip, domain, listener.port, observation.revision or "-")
print("pool", virtual.default_pool or "-")
for rule in rules:
    print("rule", rule)
