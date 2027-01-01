# SPDX-License-Identifier: MIT

"""Read one typed model field from a partial synthetic observation."""

from argparse import ArgumentParser
from importlib import import_module
import json

from bigip_control import Adaptor, Connection, FieldState, Observation, RestDriver
from bigip_control.transport.fixture import FixtureDevice

PATH = "/P/example"


# A source gives observations to the adaptor. This one knows one field of one object.
class OneField:
    name = "fixture"

    def __init__(self, field, value):
        self.field = field
        self.value = value

    def observe(self, keys):
        key, = keys
        # The record is not complete. A field that is not in it is unread, and not absent.
        record = Observation(key, source=self.name, complete=False)
        record.set(self.field, FieldState.explicit(self.value))
        return [record]


def read_field(kind, property_name, native_field, value, path=PATH):
    # Open an adaptor and give it the source. The device itself gets no request.
    fixture = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
    with Adaptor.open({"site": RestDriver(Connection.exchange(fixture))}) as adaptor:
        adaptor.add_source("site", OneField(native_field, value))
        device = adaptor.device("site")
        key = device.key(kind, path)
        # Load the object. The view has the one field from the source.
        view = device.load(keys=[key])
        observed = view.get(key)
        assert isinstance(observed, kind)
        assert not fixture.log
        # Read the field as a property. The class gives the value its type.
        return getattr(observed, property_name)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("symbol", help="qualified object type in bigip_control.model")
    parser.add_argument("property", help="Python property name")
    parser.add_argument("field", help="native field name")
    parser.add_argument("value", help="synthetic field value as JSON")
    parser.add_argument("--name", default=PATH, help="object name for the local observation")
    args = parser.parse_args()
    # Find the class of the object from its full name, for example `bigip_control.model.ltm.Pool`.
    module, _, name = args.symbol.rpartition(".")
    if not module.startswith("bigip_control.model."):
        parser.error("choose an observation type in bigip_control.model")
    kind = getattr(import_module(module), name)
    value = read_field(kind, args.property, args.field, json.loads(args.value), args.name)
    print(f"{kind.KIND} {args.property}: {value}")


if __name__ == "__main__":
    main()
