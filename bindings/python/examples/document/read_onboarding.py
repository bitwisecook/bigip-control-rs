# SPDX-License-Identifier: MIT

"""Inspect the native objects an onboarding declaration describes."""

from copy import deepcopy

from bigip_control.document import DeviceLink, Document, Finding, onboarding
from bigip_control.errors import NotLoadedError
from bigip_control.model import net

SAMPLE = {
    "class": "Device",
    "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "internal": {"class": "VLAN", "tag": 230},
        "internal-self": {
            "class": "SelfIp",
            "address": "192.0.2.7%2/24",
            "vlan": "internal",
            "trafficGroup": "/Common/traffic-group-local-only",
        },
    },
}


def read_declaration() -> Document:
    # Read the declaration and check it against the schema. This connects to no device.
    declaration = onboarding.parse(SAMPLE)
    assert isinstance(declaration.root, onboarding.Device)
    assert not any(finding.level == "error" for finding in declaration.findings)
    return declaration


def follow_network(declaration: Document):
    (self_ip,) = declaration.all(onboarding.SelfIp)
    # The VLAN is in the declaration, so the property gives the object.
    vlan = self_ip.vlan
    assert isinstance(vlan, onboarding.Vlan) and vlan.tag == 230
    link = self_ip.traffic_group
    assert isinstance(link, DeviceLink)
    assert link.path == "/Common/traffic-group-local-only"
    try:
        # The traffic group is not in the declaration. A view without that object gives an error.
        link.find(declaration.root.view)
    except NotLoadedError:
        pass
    else:
        raise AssertionError("the projected view does not include that external traffic group")
    # The native objects have the same link as the declaration.
    projected = self_ip.object
    assert isinstance(projected, net.Self)
    assert projected.name == "/Common/internal-self"
    assert projected.vlan == vlan.object
    print(f"{projected.name} uses VLAN {vlan.tag}")


def check_bad_tag() -> Finding:
    # Put a wrong value in a copy of the declaration.
    invalid = deepcopy(SAMPLE)
    invalid["Common"]["internal"]["tag"] = "not-a-number"
    declaration = onboarding.parse(invalid)
    # The library reports the path and the rule, and it does not stop.
    (finding,) = [item for item in declaration.findings if item.level == "error"]
    assert finding.path == "/Common/internal/tag" and finding.rule == "type"
    return finding


if __name__ == "__main__":
    follow_network(read_declaration())
    finding = check_bad_tag()
    print(f"{finding.level}: {finding.path} ({finding.rule})")
