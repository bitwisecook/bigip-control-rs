# SPDX-License-Identifier: MIT

"""Follow an AS3 service to its pool, monitor and iRule in a local document."""

import argparse
from copy import deepcopy
from pathlib import Path

from bigip_control.document import Document, DocumentNode, DocumentObject, UnknownObject, as3

SAMPLE = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "shop": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "front": {
                "class": "Service_HTTP",
                "virtualAddresses": ["192.0.2.10"],
                "pool": "backend",
            },
            "backend": {
                "class": "Pool",
                "members": [{"servicePort": 8080, "serverAddresses": ["192.0.2.20"]}],
            },
        },
    },
}


def read_document() -> Document:
    # Read the declaration and check it against the schema. This connects to no device.
    declaration = as3.parse(SAMPLE, as3.Adc)
    assert not declaration.findings
    return declaration


def follow_pool(declaration: Document) -> as3.Pool:
    tenants: as3.Adc = declaration.root
    # Go down the tree: tenant, application and service. Each step selects by class and name.
    tenant = tenants.objects.of(as3.Tenant)["shop"]
    application = tenant.objects.of(as3.Application)["web"]
    service = application.objects.of(as3.ServiceHttp)["front"]
    # The service names its pool. The property gives the pool itself.
    pool = service.pool
    assert isinstance(pool, as3.Pool)
    assert pool is application.objects["backend"]
    return pool


def trace_pool(declaration: Document, backend: DocumentObject) -> None:
    node: DocumentNode = backend.node
    # Each object has a node. It gives the path, the parent and the fields that the declaration
    # sets.
    assert declaration.at(node.path) is backend
    assert node.path == "/shop/web/backend"
    assert node.name == "backend"
    assert node.parent is declaration.at("/shop/web")
    assert node.has("members")
    assert not node.has("minimumMembersActive")

    # The node also gives the places that refer to the object.
    reference, = node.used_by
    assert reference.object is declaration.at("/shop/web/front")
    print(f"Reference: {reference.path} -> {node.path}")


def inspect_unknown() -> None:
    # Add an object with a class that the library does not know.
    data = deepcopy(SAMPLE)
    data["shop"]["web"]["future"] = {"class": "Example_Future_Class", "capacity": 5}
    declaration = as3.parse(data, as3.Adc)
    future = declaration.at("/shop/web/future")
    assert isinstance(future, UnknownObject)
    assert future.node.json["capacity"] == 5

    # The library keeps the object and its JSON, and reports the class.
    finding, = declaration.findings
    assert finding.rule == "unknown_class"
    assert finding.path == future.node.path
    print(f"Finding: {finding.rule} at {finding.path}")


def main():
    declaration = read_document()
    pool = follow_pool(declaration)
    assert pool.members[0].service_port == 8080
    print("AS3 service front uses backend on port 8080")
    trace_pool(declaration, pool)
    inspect_unknown()


def inspect_members(pool: as3.Pool) -> None:
    member: as3.PoolMember
    member, = pool.members
    assert isinstance(member, as3.PoolMemberStatic)
    assert member.address_discovery == "static"
    # A member can have more than one address.
    addresses = tuple(str(address.address) for address in member.server_addresses)
    assert addresses == ("198.51.100.1", "198.51.100.2") and member.service_port == 8443
    print(f"Static members: {', '.join(addresses)}; port {member.service_port}")


def inspect_monitor(pool: as3.Pool) -> None:
    # A monitor can be a word for one of AS3, or an object of the declaration.
    built_in, monitor = pool.monitors
    assert built_in == "http" and isinstance(monitor, as3.Monitor)
    assert monitor.monitor_type == "http"
    assert isinstance(monitor, as3.MonitorHttp) and monitor.receive == "ok"
    print(f"Monitor: {built_in} and {monitor.node.path}; receive {monitor.receive}")


def inspect_rule(service: as3.ServiceHttps) -> None:
    rule, = service.irules
    assert isinstance(rule, as3.IRule)
    # Go from the iRule to the service that uses it.
    reference, = rule.node.used_by
    assert reference.object is service and reference.path == "/shop/web/service/iRules/0"
    assert rule.node.has("iRule")
    print(f"Rule: {rule.node.path}; used by {reference.object.node.path}")


def inspect_backend(fixture: Path) -> None:
    # Read a declaration from a file. A warning is not an error.
    document = as3.parse(fixture.read_text(encoding="utf-8"), as3.Adc)
    assert all(finding.level != "error" for finding in document.findings)
    service = document.at("/shop/web/service")
    assert isinstance(service, as3.ServiceHttps)
    pool = service.pool
    assert isinstance(pool, as3.Pool)
    inspect_members(pool)
    inspect_monitor(pool)
    inspect_rule(service)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", type=Path, help="inspect backend references in fixtures/documents/as3.json")
    args = parser.parse_args()
    if args.backend is None:
        main()
    else:
        inspect_backend(args.backend)
