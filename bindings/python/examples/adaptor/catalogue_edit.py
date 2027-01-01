# SPDX-License-Identifier: MIT

"""Set and clear one typed draft property without sending a device request."""

from argparse import ArgumentParser
from importlib import import_module
import json

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.transport.fixture import FixtureDevice

PATH = "/P/example"


def edit_field(kind, property_name, clear_method, value, path=PATH):
    # Open an adaptor on a device that is only in memory. The pool in it has no use here.
    fixture = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
    with Adaptor.open({"site": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("site")
        key = device.key(kind, path)
        # Set the property in the draft, read it back, and clear it. The draft stays in the
        # program.
        with device.transaction() as tx:
            draft = tx.edit(key)
            setattr(draft, property_name, value)
            proposed = getattr(draft, property_name)
            getattr(draft, clear_method)()
        # The log of the device is empty, so the draft sent no request.
        assert not fixture.log
    return proposed


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("symbol", help="qualified object type in bigip_control.model")
    parser.add_argument("property", help="Python draft property name")
    parser.add_argument("clear", help="Python method that clears the proposed value")
    parser.add_argument("value", help="synthetic field value as JSON")
    parser.add_argument("--name", default=PATH, help="object name for the local draft")
    args = parser.parse_args()
    # Find the class of the object from its full name, for example `bigip_control.model.ltm.Pool`.
    module, _, name = args.symbol.rpartition(".")
    if not module.startswith("bigip_control.model."):
        parser.error("choose an observation type in bigip_control.model")
    kind = getattr(import_module(module), name)
    proposed = edit_field(kind, args.property, args.clear, json.loads(args.value), args.name)
    print(f"{kind.KIND} {args.property}: {proposed}; zero device requests")


if __name__ == "__main__":
    main()
