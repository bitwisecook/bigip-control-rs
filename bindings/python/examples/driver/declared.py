# SPDX-License-Identifier: MIT

"""Plan a change to an application of the Declarative API, and check it on a device.

The program reads the device. It changes nothing, also if the plan is ready. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python declared.py /Common/shop
"""

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.driver import declared
from bigip_control.driver.declared import Declaration, Resource


# Make a declaration with one pool. The two declarations differ only in the description.
def shop(application, description):
    return Declaration(application, [
        Resource("tm:ltm:pool", {
            "name": "web", "description": description, "members": [{"name": "192.0.2.10:80"}],
        }),
    ])


if len(sys.argv) != 2:
    sys.exit("usage: declared.py APPLICATION")
application = sys.argv[1]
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
driver = RestDriver(connection)
# The library asks for the password only when it logs in, and does not keep it.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
# Compare the two declarations. This step does not use the device.
change = declared.plan(shop(application, "before"), shop(application, "after"))

try:
    # Show the device, and the applications that it has.
    found = declared.applications(driver, providers=providers)
    print(found.device.member, found.device.version, found.device.build)
    print(*found.applications, sep="\n")
    # Show the objects of the application, if the device has it.
    observed = declared.application(driver, application, providers=providers).application
    for resource in observed.resources if observed is not None else ():
        print(resource.kind, resource.path)
    # Show the objects and the properties that the plan changes.
    for step in change.changes:
        print(step.resource.kind, step.resource.name, *step.properties)
    # Ask the device if the plan can start. A blocker tells why it cannot.
    check = declared.check(driver, change, providers=providers)
    print("ready", str(check.ready).lower())
    print(*check.blockers, sep="\n")
    # The device does not always confirm a property. Show each one that needs a check by a person.
    for doubt in check.comparison.unconfirmed if check.comparison is not None else ():
        print(doubt.resource.kind, doubt.resource.name, doubt.property)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
