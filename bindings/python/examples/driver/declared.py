# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.driver import declared
from bigip_control.driver.declared import Declaration, Resource


def shop(application, description):
    return Declaration(application, [
        Resource("tm:ltm:pool", {
            "name": "web", "description": description, "members": [{"name": "192.0.2.10:80"}],
        }),
    ])


if len(sys.argv) != 2:
    sys.exit("usage: declared.py APPLICATION")
application = sys.argv[1]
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
change = declared.plan(shop(application, "before"), shop(application, "after"))

try:
    found = declared.applications(driver, providers=providers)
    print(found.device.member, found.device.version, found.device.build)
    print(*found.applications, sep="\n")
    observed = declared.application(driver, application, providers=providers).application
    for resource in observed.resources if observed is not None else ():
        print(resource.kind, resource.path)
    for step in change.changes:
        print(step.resource.kind, step.resource.name, *step.properties)
    check = declared.check(driver, change, providers=providers)
    print("ready", str(check.ready).lower())
    print(*check.blockers, sep="\n")
    for doubt in check.comparison.unconfirmed if check.comparison is not None else ():
        print(doubt.resource.kind, doubt.resource.name, doubt.property)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
