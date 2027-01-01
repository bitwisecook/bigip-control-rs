# SPDX-License-Identifier: MIT

"""Read the saved syslog and log rotation singletons in a local SCF."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import sys

CONFIGURATION = """
sys syslog {
    auth-priv-from notice
    auth-priv-to emerg
    console-log enabled
    iso-date enabled
}
sys log-rotate {
    common-backlogs 7
    max-file-size 10485760
    ilx-rotations 5
}
"""


def inspect_syslog(device: Device) -> None:
    # The device has one object for syslog, so its name is empty. Two levels set the range of the
    # messages.
    key = device.key(sys.Syslog, "")
    settings = device.load(keys=[key]).get(key)
    assert isinstance(settings, sys.Syslog) and settings.name == ""
    assert settings.auth_priv_from == sys.SyslogAuthPrivFrom.NOTICE
    assert settings.auth_priv_to == sys.SyslogAuthPrivTo.EMERG
    assert settings.console_log is True and settings.iso_date is True
    print(f"Syslog: auth-priv {settings.auth_priv_from} to {settings.auth_priv_to}; "
          f"console {settings.console_log}, ISO date {settings.iso_date}")


def inspect_rotation(device: Device) -> None:
    # This object sets how many old log files the device keeps, and when a file is too large.
    key = device.key(sys.LogRotate, "")
    rotation = device.load(keys=[key]).get(key)
    assert isinstance(rotation, sys.LogRotate) and rotation.name == ""
    assert rotation.common_backlogs == 7 and rotation.max_file_size == 10485760
    assert rotation.ilx_rotations == 5
    print(f"Log rotation: common backlogs {rotation.common_backlogs}; "
          f"maximum size {rotation.max_file_size}; iApps LX rotations {rotation.ilx_rotations}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "logging.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_syslog(device)
            inspect_rotation(device)
