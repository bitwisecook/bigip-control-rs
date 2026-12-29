# SPDX-License-Identifier: MIT

"""Plan a change to an application of the Declarative API, and check it on a device.

The program reads the device. It changes nothing, also if the plan is ready. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python declared.py /Common/shop

For local planning, saved comparison and rehearsal without a connection, run:

    python declared.py --fixture

For the inventory and diagnostic reads with an in-memory REST exchange, run:

    python declared.py --inventory-fixture
"""

from os import environ
import json
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.driver import declared
from bigip_control.driver.declared import (
    Action, ApplicationRead, Applications, ApplyError, BlockerReason, Check, Comparison, Declaration,
    DeclarationError, DeclarationReason, Doubt, Fault, Member, ObservedApplication, Outcome, Resource, ResourceAction,
)
from bigip_control.transport import Exchange, Response


# Make a declaration with one pool. The two declarations differ only in the description.
def shop(application, description):
    return Declaration(application, [
        Resource("tm:ltm:pool", {
            "name": "web", "description": description, "members": [{"name": "192.0.2.10:80"}],
        }),
    ])


def plan_fixture():
    previous, desired = shop("/Common/shop", "before"), shop("/Common/shop", "after")
    change = declared.plan(previous, desired)
    step, = change.changes
    assert change.action is Action.REPLACE and step.action is ResourceAction.UPDATE
    assert step.resource == Member("tm:ltm:pool", "web")
    assert step.properties == ("description",) and change.inverse().desired == previous
    print(f"Plan: {change.action.value} {step.resource.name}.{step.properties[0]}")

    invalid = Declaration("/Common/shop", [Resource("tm:ltm:pool:poolstate", {"name": "web"})])
    try:
        declared.plan(None, invalid)
    except DeclarationError as error:
        assert error.reason is DeclarationReason.RESPONSE_KIND
        print(f"Declaration refused: use {error.fields['declared']}")
    else:
        raise AssertionError("Expected a declaration error")
    return change


def compare_fixture(desired):
    response = {
        "name": "/Common/shop", "partition": "Common",
        "resources": [{"kind": "tm:ltm:pool", "properties": {
            "fullPath": "/Common/shop/web", "description": "other",
            "members": [{"name": "192.0.2.10:80"}],
        }}],
    }
    compared = declared.compare(desired, response)
    observed: ObservedApplication = compared.application
    comparison: Comparison = compared.comparison
    resource, = observed.resources
    unconfirmed, = comparison.unconfirmed
    assert unconfirmed.doubt is Doubt.DIFFERENT
    assert resource.properties["description"] == "other"
    print(f"Saved read: {resource.path} {unconfirmed.property} {unconfirmed.doubt.value}")


def rehearse_fixture(change):
    applied = declared.rehearse(change)
    assert applied.comparison is not None and applied.comparison.is_confirmed
    print(f"Rehearsed: {applied.action.value} confirmed")

    try:
        declared.rehearse(change, current=shop("/Common/other", "other"))
    except ApplyError as error:
        blocker, = error.blockers
        assert error.outcome is Outcome.BLOCKED and blocker.reason is BlockerReason.ABSENT
        print(f"Blocked: {blocker.reason.value} {error.delivery}")
    else:
        raise AssertionError("Expected an absent application blocker")

    try:
        declared.rehearse(change, fault=Fault.LOSE_RESPONSE)
    except ApplyError as error:
        assert error.outcome is Outcome.UNCERTAIN and error.observed is not None
        resource = next(item for item in error.observed.resources if item.kind == "tm:ltm:pool")
        assert resource.properties["description"] == "after"
        print(f"Uncertain: {error.delivery}; simulated read returned {resource.properties['description']}")
    else:
        raise AssertionError("Expected an uncertain outcome")


class FixtureInventory(Exchange):
    def __init__(self):
        self.requests = []

    def send(self, request):
        assert request.method == "GET"
        self.requests.append(request.target)
        collection = "/mgmt/shared/declarative/app-service"
        replies = {
            "/mgmt/tm/sys/version": {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
            }}}}},
            "/mgmt/tm/cm/device": {"items": [{"selfDevice": True, "machineId": "fixture"}]},
            collection: [{"name": "/Common/shop", "partition": "Common"}],
            f"{collection}/~Common~shop": {"name": "/Common/shop", "partition": "Common", "resources": [{
                "kind": "tm:ltm:pool", "properties": {
                    "fullPath": "/Common/shop/web", "description": "before", "members": [{"name": "192.0.2.10:80"}],
                },
            }]},
        }
        if request.target == f"{collection}/~Common~missing":
            return Response(404, (), json.dumps({"code": 404, "message": "not found"}).encode())
        return Response(200, (), json.dumps(replies[request.target]).encode())


def inventory_fixture():
    exchange = FixtureInventory()
    driver = RestDriver(Connection.exchange(exchange))
    inventory: Applications = declared.applications(driver)
    observed: ApplicationRead = declared.application(driver, "/Common/shop")
    missing: ApplicationRead = declared.application(driver, "/Common/missing")
    assert inventory.applications == ("/Common/shop",)
    assert observed.device == inventory.device == missing.device
    assert observed.application is not None and missing.application is None
    assert observed.application.resources[0].path == "/Common/shop/web"
    print(f"Inventory: {inventory.device.member} {inventory.applications[0]}")
    print("Read: /Common/shop/web; /Common/missing absent")

    previous = shop("/Common/shop", "before")
    unchanged = declared.plan(previous, previous)
    diagnostic: Check = declared.check(driver, unchanged)
    assert diagnostic.ready and diagnostic.comparison is not None and diagnostic.comparison.is_confirmed
    print("Check unchanged: ready with confirmed read")

    replace_missing = declared.plan(shop("/Common/missing", "before"), shop("/Common/missing", "after"))
    diagnostic = declared.check(driver, replace_missing)
    assert not diagnostic.ready and diagnostic.comparison is None
    blocker, = diagnostic.blockers
    assert blocker.reason is BlockerReason.ABSENT
    print(f"Check replacement: blocked {blocker.reason.value}")
    print(f"Exchange: {len(exchange.requests)} GET requests, no writes")


if sys.argv[1:] == ["--inventory-fixture"]:
    inventory_fixture()
    sys.exit(0)

if sys.argv[1:] == ["--fixture"]:
    change = plan_fixture()
    compare_fixture(change.desired)
    rehearse_fixture(change)
    sys.exit(0)


if len(sys.argv) != 2:
    sys.exit("usage: declared.py APPLICATION | --fixture | --inventory-fixture")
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
