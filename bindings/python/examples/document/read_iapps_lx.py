# SPDX-License-Identifier: MIT

"""Inspect typed inputs and a transition token in a local iApps LX block."""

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
    # Read the block. The type of each input sets the type of its value.
    block = iapps_lx.parse(INPUT).root
    assert isinstance(block, iapps_lx.Block) and block.input_properties
    number, reference = block.input_properties
    number_property: iapps_lx.Property = number
    assert isinstance(number_property, iapps_lx.PropertyNumber) and number_property.value == 80
    assert isinstance(reference, iapps_lx.PropertyReference)
    link = reference.value
    assert isinstance(link, DeviceLink) and link.path == "/Common/web"
    print(f"Port {number_property.value}, pool {link.path}")


def read_transition_input() -> iapps_lx.Block:
    # The state "BINDING" asks the device to activate the block. The device gives the ID and the
    # generation later.
    document = iapps_lx.parse({
        **INPUT,
        "state": "BINDING",
        "configProcessorAffinity": {"processorPolicy": "LOAD_BALANCED"},
        "inputProperties": [
            {
                "id": "useCache",
                "type": "BOOLEAN",
                "value": False,
                "metaData": {"displayName": "Use cache", "isRequired": True},
            },
            *INPUT["inputProperties"],
        ],
    })
    block = document.root
    assert not document.findings and isinstance(block, iapps_lx.Block)
    assert block.state == iapps_lx.BlockState.BINDING
    assert block.id is None and block.generation is None
    print(f"Local state token {block.state}; ID {block.id}, generation {block.generation}")
    return block


def read_boolean(block: iapps_lx.Block) -> iapps_lx.PropertyBoolean:
    # Find an input by its ID. A boolean input has its own class.
    option = next(prop for prop in block.input_properties if prop.id == "useCache")
    assert isinstance(option, iapps_lx.PropertyBoolean)
    assert option.type == iapps_lx.PropertyType.BOOLEAN and option.value is False
    print(f"Input {option.id}: {option.type} {option.value}")
    return option


def read_metadata(option: iapps_lx.PropertyBoolean) -> None:
    # The metadata tells a user interface how to show the input.
    metadata = option.meta_data
    assert isinstance(metadata, iapps_lx.PropertyMetaData)
    assert metadata.display_name == "Use cache" and metadata.is_required is True
    print(f"Input metadata: {metadata.display_name}, required {metadata.is_required}")


def read_affinity(block: iapps_lx.Block) -> None:
    # The policy tells on which device the processor runs.
    affinity = block.config_processor_affinity
    assert isinstance(affinity, iapps_lx.BlockConfigProcessorAffinity)
    assert affinity.processor_policy == "LOAD_BALANCED"
    print(f"Declared processor policy {affinity.processor_policy}")


if __name__ == "__main__":
    read_block()
    local_block = read_transition_input()
    read_metadata(read_boolean(local_block))
    read_affinity(local_block)
