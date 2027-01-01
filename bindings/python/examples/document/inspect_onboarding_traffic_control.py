# SPDX-License-Identifier: MIT

"""Compare declared traffic controls with their projection and a saved archive."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.document import onboarding
from bigip_control.model import ltm

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {"class": "Tenant", "review": {
        "class": "TrafficControl", "acceptIpOptions": False, "acceptIpSourceRoute": False,
        "allowIpSourceRoute": False, "maxIcmpRate": 120, "pathMtuDiscovery": True, "minPathMtu": 576,
    }},
}
ARCHIVE = """
ltm global-settings traffic-control {
    accept-ip-options disabled
    accept-ip-source-route disabled
    allow-ip-source-route disabled
    max-icmp-rate 80
    path-mtu-discovery enabled
    min-path-mtu 512
}
"""


def inspect_declaration() -> None:
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    control = document.at("/Common/review")
    assert isinstance(control, onboarding.TrafficControl)
    assert control.accept_ip_options is False
    assert control.accept_ip_source_route is False and control.allow_ip_source_route is False
    assert control.path_mtu_discovery is True
    print(f"Declared traffic control: IP options {control.accept_ip_options}, ICMP rate {control.max_icmp_rate}, minimum Path MTU {control.min_path_mtu}")
    # The device has one object for these settings, so it has no name.
    projected = control.object
    assert isinstance(projected, ltm.GlobalSettingsTrafficControl) and projected.name == ""
    assert projected.accept_ip_options is False
    assert projected.accept_ip_source_route is False and projected.allow_ip_source_route is False
    assert projected.path_mtu_discovery == control.path_mtu_discovery
    assert (projected.max_icmp_rate, projected.min_path_mtu) == (control.max_icmp_rate, control.min_path_mtu) == (120, 576)
    print(f"Projected singleton: ICMP rate {projected.max_icmp_rate}, minimum Path MTU {projected.min_path_mtu}")


def inspect_saved_settings(device: Device) -> None:
    # Compare the declaration with a saved configuration. Its rate and its smallest MTU can be
    # different.
    key = device.key(ltm.GlobalSettingsTrafficControl, "")
    saved = device.load(keys=[key]).get(key)
    assert isinstance(saved, ltm.GlobalSettingsTrafficControl)
    assert saved.accept_ip_options is False and saved.path_mtu_discovery is True
    assert (saved.max_icmp_rate, saved.min_path_mtu) == (80, 512)
    print(f"Saved singleton: ICMP rate {saved.max_icmp_rate}, minimum Path MTU {saved.min_path_mtu}")


if __name__ == "__main__":
    inspect_declaration()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "traffic-control.scf"
        path.write_text(ARCHIVE, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            inspect_saved_settings(adaptor.device("archive"))
