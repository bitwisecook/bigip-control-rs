# SPDX-License-Identifier: MIT

"""Inspect management and provisioning settings in an onboarding declaration."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.document import Document, onboarding
from bigip_control.document.onboarding import ManagementRouteType as DeclaredRouteType
from bigip_control.errors import UnsupportedError
from bigip_control.model import sys
from bigip_control.model.sys import ManagementRouteType as NativeRouteType

SAMPLE = {
    "class": "Device",
    "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "address": {"class": "ManagementIp", "address": "192.0.2.18/24"},
        "support": {
            "class": "ManagementRoute", "network": "198.51.100.0/24",
            "gw": "192.0.2.1", "mtu": 1400,
        },
        "discard": {"class": "ManagementRoute", "network": "203.0.113.0/24", "type": "blackhole"},
        "modules": {"class": "Provision", "ltm": "nominal", "gtm": "none"},
    },
}


def read_address(document: Document) -> None:
    address = document.at("/Common/address")
    assert isinstance(address, onboarding.ManagementIp)
    assert str(address.address) == "192.0.2.18/24"
    native_address = address.object
    assert isinstance(native_address, sys.ManagementIp) and native_address.name == str(address.address)
    try:
        # The declaration does not set the MTU, so a typed read gives an error.
        _ = native_address.mtu
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Management address {native_address.name}; projected MTU {error.code}")
    else:
        raise AssertionError("Expected the declaration projection to omit MTU")


def read_routes(document: Document) -> None:
    route = document.at("/Common/support")
    assert isinstance(route, onboarding.ManagementRoute)
    # A route for the management port has its own class.
    native_route = route.object
    assert isinstance(native_route, sys.ManagementRoute)
    assert str(native_route.network) == str(route.network) == "198.51.100.0/24"
    assert str(native_route.gateway) == str(route.gw) == "192.0.2.1"
    assert native_route.mtu == route.mtu == 1400
    print(f"Management route {native_route.network} via {native_route.gateway}; MTU {native_route.mtu}")

    # This route drops its traffic, so it has no gateway.
    discard = document.at("/Common/discard")
    assert isinstance(discard, onboarding.ManagementRoute)
    assert discard.type == DeclaredRouteType.BLACKHOLE and discard.gw is None
    assert discard.object.type == NativeRouteType.BLACKHOLE
    print(f"Management route {discard.network}; {discard.type}")


def read_modules(document: Document) -> None:
    modules = document.at("/Common/modules")
    assert isinstance(modules, onboarding.Provision)
    assert dict(modules.entries) == {"ltm": "nominal", "gtm": "none"}
    # Each module of the declaration makes one native object.
    levels = {}
    for module in modules.native_objects:
        assert isinstance(module, sys.Provision)
        levels[module.name] = module.level
    assert levels == {"ltm": sys.ProvisionLevel.NOMINAL, "gtm": sys.ProvisionLevel.NONE}
    print(f"Requested module levels: gtm {levels['gtm']}; ltm {levels['ltm']}")


def read_saved_module(device: Device) -> None:
    # Compare this with a saved configuration, where the module has another level.
    key = device.key(sys.Provision, "ltm")
    saved = device.load(keys=[key]).get(key)
    assert isinstance(saved, sys.Provision)
    assert saved.level == sys.ProvisionLevel.MINIMUM
    print(f"Saved module level: ltm {saved.level}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(SAMPLE)
    assert not document.findings
    read_address(document)
    read_routes(document)
    read_modules(document)
    with TemporaryDirectory() as directory:
        path = Path(directory) / "saved.scf"
        path.write_text("sys provision ltm {\n    level minimum\n}\n", encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            read_saved_module(adaptor.device("archive"))
