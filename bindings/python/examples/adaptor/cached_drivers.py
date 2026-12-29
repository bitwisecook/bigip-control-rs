# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Show the pools of a device from a cache, and then from the device.

The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing. Set
BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first. With
BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does not use SSH.

    python cached_drivers.py
"""

from datetime import UTC, datetime, timedelta
from os import environ

from bigip_control import (
    Adaptor, CachedDriver, Connection, DriverList, Providers, RestDriver, TmshDriver,
)
from bigip_control.model import ltm

host, account = environ["BIGIP_HOST"], environ["BIGIP_USERNAME"]
https = Connection.https(
    f"{host}:{environ.get('BIGIP_REST_PORT', '443')}", account,
    # Always verify the certificate of a real device. Only the local test server has none.
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
if environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
    shell = Connection.shell_over_rest(https)
else:
    shell = Connection.ssh(host, account, environ["BIGIP_KNOWN_HOSTS"])

# Make one driver for each connection. This step does not connect to the device.
rest = RestDriver(https)
tmsh = TmshDriver(shell)

# Put the two drivers in a list. A read uses iControl REST first.
# The tmsh driver gives what iControl REST does not have.
both = DriverList([rest, tmsh])

# Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
# The result is a driver, so you can also put it in another list.
driver = CachedDriver(both, max_age=timedelta(minutes=5))

# Open the device. The adaptor does not know that the driver has a cache.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": driver}, providers).device("site")

# Load the pools two times. The first load reads from the device.
# The second load uses the cache and sends no request.
device.load(ltm.Pool)
view = device.load(ltm.Pool)

# Show each pool. The types and the links are the same as without a cache.
for name, pool in view.all(ltm.Pool).items():
    print(f"{name}: {len(pool.members)} members")

# Show the age of the data. The view keeps the time at which the device answered.
if view.read_at is not None:
    print(f"the data is {(datetime.now(UTC) - view.read_at).seconds} seconds old")

# Load the pools from the device again. Use this step when the age of the data is important.
# The cache keeps the new answer. A write always reads from the device, so it does not need this step.
fresh = device.load(ltm.Pool, max_age=timedelta(0))
print(f"the device has {len(fresh.all(ltm.Pool))} pools now")

# Show what the cache holds, and how many answers it gave.
for cache in device.caches():
    print(f"{cache.entries} answers kept, {cache.hits} given")
