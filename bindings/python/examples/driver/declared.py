# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control.adaptor import Adaptor
from bigip_control.driver.declared import Declaration, Resource, plan
from bigip_control.transport import IControlRest


def shop(application, description):
    return Declaration(application, [
        Resource("tm:ltm:pool", {
            "name": "web", "description": description, "members": [{"name": "192.0.2.10:80"}],
        }),
    ])


application, *options = sys.argv[1:]
host = environ["BIGIP_HOST"]
device = Adaptor(driver=IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
))
change = plan(shop(application, "before"), shop(application, "after"))
if "--apply" in options:
    applied = device.apply_declared(change, only_writer=True)
    print(applied.application, applied.action.value)
    sys.exit()

found = device.declared_applications()
print(found.device.member, found.device.version, found.device.build)
print(*found.applications, sep="\n")
observed = device.declared_application(application).application
for resource in observed.resources if observed is not None else ():
    print(resource.kind, resource.path)
for step in change.changes:
    print(step.resource.kind, step.resource.name, *step.properties)
check = device.check_declared(change)
print("ready", str(check.ready).lower())
print(*check.blockers, sep="\n")
for doubt in check.comparison.unconfirmed if check.comparison is not None else ():
    print(doubt.resource.kind, doubt.resource.name, doubt.property)
