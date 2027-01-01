# SPDX-License-Identifier: MIT

"""Inspect package metadata, child references and nested input before a checked action."""

from bigip_control.document import DeviceLink, iapps_lx

TEMPLATE_CHILD = "12345678-9abc-4def-8123-456789abcdef"
CURRENT_CHILD = "abc12345-1234-4abc-8123-456789abcdef"
BLOCK_URL = "https://example.invalid/mgmt/shared/iapp/blocks"

INPUT = {
    "name": "checkout",
    "sourcePackage": {"packageName": "checkout-template"},
    "audit": {"intervalSeconds": 120, "policy": "NOTIFY_ONLY"},
    "subBlocks": {
        "initialBlocks": [{"link": f"{BLOCK_URL}/{TEMPLATE_CHILD}"}],
        "blocks": [{"link": f"{BLOCK_URL}/{CURRENT_CHILD}"}],
    },
    "inputProperties": [
        {
            "id": "delivery",
            "type": "STRING",
            "value": "canary",
            "metaData": {
                "displayName": "Delivery mode",
                "isRequired": True,
                "uiHints": {"list": {"uiType": "select", "dataList": ["blue", "canary"]}},
            },
        },
        {"id": "limits", "type": "PROPERTIES", "value": [{"id": "connections", "type": "NUMBER", "value": 20}]},
    ],
}


def read_package(block: iapps_lx.Block) -> None:
    # The block comes from a package. The device gives the ID and the generation later, so they
    # are empty.
    package = block.source_package
    assert isinstance(package, iapps_lx.BlockSourcePackage)
    assert package.package_name == "checkout-template"
    print(f"Package label: {package.package_name}; block ID {block.id}, generation {block.generation}")


def read_audit(block: iapps_lx.Block) -> None:
    # The device compares the block with its configuration each two minutes, and only tells about
    # a difference.
    audit = block.audit
    assert isinstance(audit, iapps_lx.BlockAudit)
    assert audit.interval_seconds == 120 and audit.policy == iapps_lx.BlockAuditPolicy.NOTIFY_ONLY
    print(f"Audit settings: {audit.policy} every {audit.interval_seconds} s")


def read_children(block: iapps_lx.Block) -> None:
    children = block.sub_blocks
    assert isinstance(children, iapps_lx.BlockSubBlocks)
    assert children.initial_blocks is not None and children.blocks is not None
    # A block can have child blocks. The first list is from the template, and the second list is
    # from this block.
    (initial,) = children.initial_blocks
    (current,) = children.blocks
    assert isinstance(initial, DeviceLink) and isinstance(current, DeviceLink)
    assert initial.path == TEMPLATE_CHILD and current.path == CURRENT_CHILD
    assert initial.kinds == current.kinds == ("sys/iapps-lx-block",)
    assert current.address == f"{BLOCK_URL}/{CURRENT_CHILD}"
    print(f"Child references: initial {initial.path}; supplied blocks {current.path}")


def read_string(option: iapps_lx.Property) -> iapps_lx.PropertyMetaData:
    assert isinstance(option, iapps_lx.PropertyString) and option.type == iapps_lx.PropertyType.STRING
    assert option.id == "delivery" and option.value == "canary"
    # An input has an ID, a value, and facts for the user interface.
    metadata = option.meta_data
    assert isinstance(metadata, iapps_lx.PropertyMetaData)
    print(f"String input: {option.id} = {option.value}; label {metadata.display_name}")
    return metadata


def read_hints(metadata: iapps_lx.PropertyMetaData) -> iapps_lx.PropertyMetaDataUiHintsList:
    hints = metadata.ui_hints
    assert isinstance(hints, iapps_lx.PropertyMetaDataUiHints)
    # The user interface shows a list with these values.
    options = hints.list
    assert isinstance(options, iapps_lx.PropertyMetaDataUiHintsList)
    print(f"UI hints: list present; required metadata {metadata.is_required}")
    return options


def read_choices(options: iapps_lx.PropertyMetaDataUiHintsList) -> None:
    assert options.ui_type == "select" and options.data_list == ("blue", "canary")
    print(f"UI list: {options.ui_type}; choices {', '.join(options.data_list)}")


def read_nested_limits(limits: iapps_lx.Property) -> None:
    assert isinstance(limits, iapps_lx.PropertyProperties)
    assert limits.type == iapps_lx.PropertyType.PROPERTIES and isinstance(limits.value, tuple)
    # An input of the type "PROPERTIES" has more inputs in its value.
    (connections,) = limits.value
    assert isinstance(connections, iapps_lx.PropertyNumber) and connections.id == "connections"
    assert connections.value == 20
    print(f"Nested input: {limits.id}.{connections.id} = {connections.value}")


if __name__ == "__main__":
    # Read the block and check it against the schema. This connects to no device.
    document = iapps_lx.parse(INPUT)
    block = document.root
    assert not document.findings and isinstance(block, iapps_lx.Block)
    assert block.id is None and block.generation is None and block.state is None
    assert block.input_properties is not None
    delivery, limits = block.input_properties
    read_package(block)
    read_audit(block)
    read_children(block)
    metadata = read_string(delivery)
    read_choices(read_hints(metadata))
    read_nested_limits(limits)
