# SPDX-License-Identifier: MIT

"""Follow an AS3 service to its pool without applying the document."""

from copy import deepcopy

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
    declaration = as3.parse(SAMPLE, as3.Adc)
    assert not declaration.findings
    return declaration


def follow_pool(declaration: Document) -> as3.Pool:
    tenants: as3.Adc = declaration.root
    tenant = tenants.objects.of(as3.Tenant)["shop"]
    application = tenant.objects.of(as3.Application)["web"]
    service = application.objects.of(as3.ServiceHttp)["front"]
    pool = service.pool
    assert isinstance(pool, as3.Pool)
    assert pool is application.objects["backend"]
    return pool


def trace_pool(declaration: Document, backend: DocumentObject) -> None:
    node: DocumentNode = backend.node
    assert declaration.at(node.path) is backend
    assert node.path == "/shop/web/backend"
    assert node.name == "backend"
    assert node.parent is declaration.at("/shop/web")
    assert node.has("members")
    assert not node.has("minimumMembersActive")

    reference, = node.used_by
    assert reference.object is declaration.at("/shop/web/front")
    print(f"Reference: {reference.path} -> {node.path}")


def inspect_unknown() -> None:
    data = deepcopy(SAMPLE)
    data["shop"]["web"]["future"] = {"class": "Example_Future_Class", "capacity": 5}
    declaration = as3.parse(data, as3.Adc)
    future = declaration.at("/shop/web/future")
    assert isinstance(future, UnknownObject)
    assert future.node.json["capacity"] == 5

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


if __name__ == "__main__":
    main()
