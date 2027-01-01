# SPDX-License-Identifier: MIT

"""Inspect internal records and external file references in a saved configuration."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm, sys

CONFIGURATION = """
ltm data-group internal /Common/route-labels {
    type string
    records {
        primary {
            data checkout
        }
        fallback {
            data support
        }
    }
}
sys file data-group /Common/region-values {
    type string
    separator ":="
    size 42
    revision 3
}
ltm data-group external /Common/regions {
    external-file-name /Common/region-values
    type string
}
"""
EXTERNAL = "/Common/regions"


def read_internal(device: Device) -> None:
    name = "/Common/route-labels"
    # An internal data group has its records in the configuration. Load it, and read two records
    # by their keys.
    view = device.load(ltm.DataGroupInternal, name)
    internal = view.get(ltm.DataGroupInternal, name)
    assert internal is not None and internal.type == "string"
    primary = internal.records["primary"]
    fallback = internal.records["fallback"]
    assert isinstance(primary, ltm.DataGroupInternalRecord)
    assert isinstance(fallback, ltm.DataGroupInternalRecord)
    assert primary.data == "checkout" and fallback.data == "support"
    print(f"Internal records: primary={primary.data}, fallback={fallback.data}")


def read_external(device: Device) -> None:
    # An external data group has its records in a file. The configuration has only the name of the
    # file.
    view = device.load(ltm.DataGroupExternal, EXTERNAL)
    external = view.get(ltm.DataGroupExternal, EXTERNAL)
    assert external is not None
    links: ltm.DataGroupExternalLinks = external.links
    file_reference = links.external_file_name
    assert file_reference.name == "/Common/region-values" and file_reference.reason == "not-loaded"
    print(f"External file reference: {file_reference.name} {file_reference.reason}")


def read_file(device: Device) -> None:
    # Follow the link to the file object. It gives the size and the revision, but not the records.
    view = device.load(ltm.DataGroupExternal, EXTERNAL, follow=["external_file_name"])
    external = view.get(ltm.DataGroupExternal, EXTERNAL)
    assert external is not None
    file = external.external_file_name
    assert isinstance(file, sys.FileDataGroup) and file.name == "/Common/region-values"
    assert (file.size, file.revision, file.separator) == (42, 3, ":=")
    print(f"Saved file metadata: size {file.size}, revision {file.revision}, separator {file.separator}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "data-groups.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            read_internal(device)
            read_external(device)
            read_file(device)
