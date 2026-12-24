# SPDX-License-Identifier: MIT

"""Show the interval and the timeout of a TCP monitor.

The program reads one object from a device. It changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python monitor_timing.py /Common/tcp-check
"""

import argparse
from os import environ

from bigip_control import Adaptor, Connection, Providers
from bigip_control.model import ltm

parser = argparse.ArgumentParser(description="Read a BIG-IP TCP monitor's probe timing")
parser.add_argument("monitor", help="Qualified TCP monitor path")
args = parser.parse_args()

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
device = Adaptor.open({"site": connection}, providers).device("site")

# Read only this monitor. The view is empty if the device does not have it.
view = device.load(ltm.MonitorTcp, args.monitor)
monitor = view.get(ltm.MonitorTcp, args.monitor)
if monitor is None:
    raise SystemExit(f"{args.monitor} is not present")

# Both values are in seconds. A monitor of BIG-IP normally has both.
if monitor.interval is None or monitor.timeout is None:
    raise SystemExit(f"{args.monitor} has no timing")

# The revision goes up when a person changes the monitor on the device.
revision = monitor.observation.revision if monitor.observation else None
print(monitor.interval, monitor.timeout, revision)
