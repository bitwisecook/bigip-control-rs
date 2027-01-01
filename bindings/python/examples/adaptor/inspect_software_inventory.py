# SPDX-License-Identifier: MIT

"""Read saved software-image metadata and separate boot volume states."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import sys

IMAGE = "BIGIP-21.1.0.4.0.0.3.iso"
CONFIGURATION = """
sys software image BIGIP-21.1.0.4.0.0.3.iso {
    product BIG-IP
    version 21.1.0.4
    build 0.0.3
    verified yes
}
sys software volume HD1.1 {
    product BIG-IP
    version 21.1.0.4
    build 0.0.3
    status complete
    active
}
sys software volume HD1.2 {
    product BIG-IP
    version 21.1.0.4
    build 0.0.4
    status installing
    active no
}
"""


def inspect_image(device: Device) -> None:
    # An image is the file that an installation uses. "Verified" tells that the device checked it.
    key = device.key(sys.SoftwareImage, IMAGE)
    image = device.load(keys=[key]).get(key)
    assert isinstance(image, sys.SoftwareImage) and image.name == IMAGE
    assert (image.product, image.version, image.build) == ("BIG-IP", "21.1.0.4", "0.0.3")
    assert image.verified == "yes"
    print(f"Image {image.name}: {image.product} {image.version}, build {image.build}; reported verified {image.verified}")


def inspect_volumes(device: Device) -> None:
    # A volume is a place for one installed version. The device runs the active one, and the other
    # one can have an installation in progress.
    current_key = device.key(sys.SoftwareVolume, "HD1.1")
    other_key = device.key(sys.SoftwareVolume, "HD1.2")
    view = device.load(keys=[current_key, other_key])
    current, other = view.get(current_key), view.get(other_key)
    assert isinstance(current, sys.SoftwareVolume) and isinstance(other, sys.SoftwareVolume)
    assert current.active is True and current.status == sys.SoftwareVolumeStatus.COMPLETE
    assert other.active is False and other.status == sys.SoftwareVolumeStatus.INSTALLING
    assert (current.build, other.build) == ("0.0.3", "0.0.4")
    print(f"Volume {current.name}: active {current.active}, {current.status}, build {current.build}")
    print(f"Volume {other.name}: active {other.active}, {other.status}, build {other.build}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "software.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_image(device)
            inspect_volumes(device)
