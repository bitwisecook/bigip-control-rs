# SPDX-License-Identifier: MIT

"""Read DNS data centre, device and virtual server settings from a declaration."""

from bigip_control.document import onboarding
from bigip_control.errors import UnsupportedError
from bigip_control.model import gtm

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "reviewDc": {"class": "GSLBDataCenter", "enabled": True, "location": "Example site",
            "proberPreferred": "inside-datacenter", "proberFallback": "none"},
        "reviewServer": {"class": "GSLBServer", "serverType": "generic-host", "dataCenter": "reviewDc",
            "virtualServerDiscoveryMode": "disabled",
            "devices": [{"address": "198.51.100.40", "addressTranslation": "192.0.2.40",
                "label": "primary", "remark": "Reviewed endpoint"}],
            "virtualServers": [{"name": "app", "address": "198.51.100.42", "port": 443,
                "addressTranslation": "192.0.2.42", "addressTranslationPort": 8443, "enabled": True}]},
    },
}


def inspect_site(server: onboarding.GslbServer) -> gtm.Server:
    # Follow the reference from the server to its data centre.
    site = server.data_center
    assert isinstance(site, onboarding.GslbDataCenter)
    assert site.location == "Example site" and site.enabled is True
    assert site.prober_preferred == onboarding.GslbDataCenterProberPreferred.INSIDE_DATACENTER
    assert site.prober_fallback == onboarding.GslbDataCenterProberFallback.NONE
    assert server.server_type == onboarding.GslbServerServerType.GENERIC_HOST
    assert server.virtual_server_discovery_mode == onboarding.GslbServerVirtualServerDiscoveryMode.DISABLED
    # The native objects have the same link, and the library resolves it.
    native = server.object
    assert isinstance(native, gtm.Server) and native.product == "generic-host"
    assert str(native.virtual_server_discovery) == "disabled"
    native_site = native.datacenter
    assert isinstance(native_site, gtm.Datacenter) and native_site.name == "/Common/reviewDc"
    assert native_site.location == site.location and native.links.datacenter.reason is None
    print(f"Data centre {native_site.name}: {site.location}, prefer {site.prober_preferred}, fallback {site.prober_fallback}")
    print(f"Server {native.name}: {server.server_type}, discovery {server.virtual_server_discovery_mode}")
    return native


def inspect_device(server: onboarding.GslbServer, native: gtm.Server) -> None:
    # The device is behind a NAT, so it has an inside address and an outside address.
    (device,) = server.devices
    assert isinstance(device, onboarding.GslbServerDevices)
    assert (str(device.address), str(device.address_translation)) == ("198.51.100.40", "192.0.2.40")
    (projected,) = native.devices.values()
    assert isinstance(projected, gtm.ServerDevice) and projected.description == device.remark
    try:
        # The library cannot show two addresses in this native property, so it gives an error and
        # no wrong value.
        _ = projected.addresses
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Device {device.address} to {device.address_translation}: projected addresses {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit the native address group")


def inspect_virtual(server: onboarding.GslbServer, native: gtm.Server) -> None:
    assert server.virtual_servers is not None
    # The virtual server has an outside address and an outside port too.
    (virtual,) = server.virtual_servers
    assert isinstance(virtual, onboarding.GslbServerVirtualServers) and virtual.name == "app"
    assert (str(virtual.address), virtual.port) == ("198.51.100.42", 443)
    projected = native.virtual_servers[virtual.name]
    assert isinstance(projected, gtm.ServerVirtualServer) and projected.enabled is True
    assert str(projected.translation_address) == str(virtual.address_translation) == "192.0.2.42"
    assert projected.translation_port == virtual.address_translation_port == 8443
    try:
        # This property has the same limit.
        _ = projected.destination
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Virtual {virtual.name}: declared {virtual.address}:{virtual.port}, projected destination {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit the packed native destination")
    print(f"Projected virtual {projected.name}: translated {projected.translation_address}:{projected.translation_port}, enabled {projected.enabled}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    server = document.at("/Common/reviewServer")
    assert isinstance(server, onboarding.GslbServer)
    native = inspect_site(server)
    inspect_device(server, native)
    inspect_virtual(server, native)
