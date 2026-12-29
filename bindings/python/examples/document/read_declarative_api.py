# SPDX-License-Identifier: MIT

"""Inspect the virtual server and pool projected from a local declaration."""

from bigip_control.document import declarative_api
from bigip_control.errors import UnsupportedError
from bigip_control.model import ltm

INPUT = {
    "name": "shop",
    "partition": "Store",
    "resources": [
        {
            "kind": "tm:ltm:virtual",
            "properties": {"name": "https", "destination": "192.0.2.1:443", "pool": "web"},
        },
        {"kind": "tm:ltm:unknown", "properties": {"name": "unsupported"}},
        {
            "kind": "tm:ltm:pool",
            "properties": {"name": "web", "members": [{"name": "192.0.2.9:80"}]},
        },
    ],
}


def inspect_application():
    application = declarative_api.parse(INPUT).root
    assert isinstance(application, declarative_api.Application)
    server, unsupported, pool = application.resources
    resource: declarative_api.Resource = server
    listener = resource.object
    target = pool.object
    assert isinstance(listener, ltm.Virtual) and isinstance(target, ltm.Pool)
    assert listener.default_pool == target
    assert application.view.get(ltm.Virtual, listener.name) == listener
    try:
        _ = unsupported.object
    except UnsupportedError as error:
        assert error.code == "bigip.declared.kind"
    else:
        raise AssertionError("an unsupported resource cannot produce a native object")
    print(f"{listener.name} uses {target.name}")


if __name__ == "__main__":
    inspect_application()
