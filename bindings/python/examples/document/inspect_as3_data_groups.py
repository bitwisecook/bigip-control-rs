# SPDX-License-Identifier: MIT

"""Inspect declared data groups with three key types and a device file reference."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/web"
# Each group has another type of key. The last group takes its records from a file.
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "hosts": {
                "class": "Data_Group",
                "keyDataType": "string",
                "records": [
                    {"key": "images.example.test", "value": "images"},
                    {"key": "shop.example.test"},
                ],
            },
            "segments": {
                "class": "Data_Group",
                "keyDataType": "ip",
                "records": [{"key": "192.0.2.0/24", "value": "review"}],
            },
            "codes": {
                "class": "Data_Group",
                "keyDataType": "integer",
                "records": [{"key": 17, "value": "review"}],
            },
            "fileBacked": {
                "class": "Data_Group",
                "storageType": "external",
                "keyDataType": "string",
                "dataGroupFile": {"bigip": "/Common/checkout-file"},
            },
        },
    },
}


def read_groups(document: Document) -> dict[str, as3.DataGroup]:
    groups = {}
    for name in ("hosts", "segments", "codes", "fileBacked"):
        # Find the group by its path. The class tells if the records are in the declaration or in
        # a file.
        group = document.at(f"{APPLICATION}/{name}")
        assert isinstance(group, as3.DataGroup)
        if isinstance(group, as3.DataGroupInternal):
            assert group.storage_type == as3.DataGroupStorageType.INTERNAL
        else:
            assert isinstance(group, as3.DataGroupExternal)
            assert group.storage_type == as3.DataGroupStorageType.EXTERNAL
        groups[name] = group
        print(f"{name}: {group.storage_type} group; key type {group.key_data_type}")
    return groups


def read_strings(string_group: as3.DataGroup) -> None:
    assert isinstance(string_group, as3.DataGroupInternalString)
    # The second record has no value, so the property gives `None`.
    images, shop = string_group.records
    assert isinstance(images, as3.DataGroupRecordsStringRecords)
    assert isinstance(shop, as3.DataGroupRecordsStringRecords)
    assert (images.key, images.value) == ("images.example.test", "images")
    assert (shop.key, shop.value) == ("shop.example.test", None)
    print(f"String records: {images.key} -> {images.value}; {shop.key} has no declared value")


def read_networks(network_group: as3.DataGroup) -> None:
    assert isinstance(network_group, as3.DataGroupInternalIp)
    # A key of this type is a network, and the library parses it.
    (network_record,) = network_group.records
    assert isinstance(network_record, as3.DataGroupRecordsIpRecords)
    assert str(network_record.key) == "192.0.2.0/24" and network_record.value == "review"
    print(f"Network record: {network_record.key} -> {network_record.value}")


def read_integers(integer_group: as3.DataGroup) -> None:
    assert isinstance(integer_group, as3.DataGroupInternalInteger)
    # A key of this type is a number.
    (integer_record,) = integer_group.records
    assert isinstance(integer_record, as3.DataGroupRecordsIntegerRecords)
    assert integer_record.key == 17 and integer_record.value == "review"
    print(f"Integer record: {integer_record.key} -> {integer_record.value}")


def read_file_reference(group: as3.DataGroup) -> None:
    assert isinstance(group, as3.DataGroupExternal)
    # The file must already be on the device. The declaration has only a reference to it.
    link = group.data_group_file
    assert isinstance(link, DeviceLink)
    assert link.path == "/Common/checkout-file" and link.kinds == ("sys/file/data-group",)
    print(f"Declared file reference: {link.path} ({link.kinds[0]})")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    groups = read_groups(document)
    read_strings(groups["hosts"])
    read_networks(groups["segments"])
    read_integers(groups["codes"])
    read_file_reference(groups["fileBacked"])
