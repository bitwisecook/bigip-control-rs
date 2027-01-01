# SPDX-License-Identifier: MIT

"""Read saved SSH and HTTPS management service settings from an archive."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import sys

CONFIGURATION = """
sys sshd {
    allow { 198.51.100.0/24 }
    inactivity-timeout 300
    port 22
    log-level info
}
sys httpd {
    allow { 192.0.2.0/24 }
    auth-pam-idle-timeout 600
    ssl-verify-client require
}
"""


def inspect_ssh(device: Device) -> None:
    # The device has one object for SSH, so its name is empty.
    key = device.key(sys.Sshd, "")
    ssh = device.load(keys=[key]).get(key)
    assert isinstance(ssh, sys.Sshd)
    assert ssh.allow is not None
    assert tuple(map(str, ssh.allow)) == ("198.51.100.0/24",)
    assert (ssh.inactivity_timeout, ssh.port) == (300, 22)
    assert ssh.log_level == sys.SshdLogLevel.INFO
    print(f"SSH: {ssh.allow[0]}, inactivity timeout {ssh.inactivity_timeout} seconds, port {ssh.port}, log {ssh.log_level}")


def inspect_https(device: Device) -> None:
    # The object for HTTPS controls the Configuration utility and iControl REST.
    key = device.key(sys.Httpd, "")
    https = device.load(keys=[key]).get(key)
    assert isinstance(https, sys.Httpd)
    assert https.allow is not None
    assert tuple(map(str, https.allow)) == ("192.0.2.0/24",)
    assert https.auth_pam_idle_timeout == 600
    assert https.ssl_verify_client == sys.HttpdSslVerifyClient.REQUIRE
    print(f"HTTPS: {https.allow[0]}, PAM idle timeout {https.auth_pam_idle_timeout} seconds, client certificate {https.ssl_verify_client}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "management.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_ssh(device)
            inspect_https(device)
