# SPDX-License-Identifier: MIT

"""Inspect numeric and reference inputs in a local iApps LX block."""

from bigip_control.document import DeviceLink, iapps_lx

INPUT = {
    "name": "shop",
    "inputProperties": [
        {"id": "port", "type": "NUMBER", "value": 80},
        {
            "id": "pool",
            "type": "REFERENCE",
            "value": {"link": "https://example.invalid/mgmt/tm/ltm/pool/~Common~web"},
        },
    ],
}


def read_block():
    block = iapps_lx.parse(INPUT).root
    assert isinstance(block, iapps_lx.Block) and block.input_properties
    number, reference = block.input_properties
    number_property: iapps_lx.Property = number
    assert isinstance(number_property, iapps_lx.PropertyNumber) and number_property.value == 80
    assert isinstance(reference, iapps_lx.PropertyReference)
    link = reference.value
    assert isinstance(link, DeviceLink) and link.path == "/Common/web"
    print(f"Port {number_property.value}, pool {link.path}")


if __name__ == "__main__":
    read_block()
