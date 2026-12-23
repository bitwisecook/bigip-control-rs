# SPDX-License-Identifier: MIT

import argparse
from os import environ

from bigip_control import Adaptor, Connection, Providers, RestDriver
from bigip_control.model import ltm

parser = argparse.ArgumentParser(description="Read a BIG-IP TCP monitor's probe timing")
parser.add_argument("monitor", help="Qualified TCP monitor path")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
driver = RestDriver(connection)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": driver}, providers).device("site")

key = device.key("ltm/monitor/tcp", args.monitor)
observation = device.load(keys=[key]).get(key)
if observation is None or observation.presence != "present":
    raise SystemExit(f"{args.monitor} is not present")
monitor = ltm.MonitorTcp(observation)
if monitor.interval is None or monitor.timeout is None:
    raise SystemExit(f"{args.monitor} has no timing")
print(monitor.interval, monitor.timeout, observation.revision)
