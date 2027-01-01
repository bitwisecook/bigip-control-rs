# SPDX-License-Identifier: MIT

"""Read explicit and omitted SSH and HTTPS settings in a local declaration."""

from bigip_control.document import Document, onboarding
from bigip_control.errors import UnsupportedError
from bigip_control.model import sys


# Make the declaration two times: with all the settings, and without them.
def configuration(*, explicit: bool) -> dict:
    ssh = {"class": "SSHD"}
    https = {"class": "HTTPD"}
    if explicit:
        ssh.update(allow=["198.51.100.0/24"], inactivityTimeout=300, banner="Authorised access only")
        https.update(allow=["192.0.2.0/24"], authPamIdleTimeout=600, maxClients=16)
    return {"class": "Device", "schemaVersion": "1.47.0", "Common": {
        "class": "Tenant", "managementSsh": ssh, "managementHttps": https,
    }}


def inspect_ssh(document: Document) -> None:
    ssh_declared = document.at("/Common/managementSsh")
    assert isinstance(ssh_declared, onboarding.Sshd)
    # Compare the declaration with the native object. Some names are different, for example that
    # of the banner.
    ssh_projected = ssh_declared.object
    assert isinstance(ssh_projected, sys.Sshd)
    assert ssh_declared.allow == ("198.51.100.0/24",) and ssh_projected.allow is not None
    assert tuple(map(str, ssh_projected.allow)) == ssh_declared.allow
    assert ssh_declared.inactivity_timeout == ssh_projected.inactivity_timeout == 300
    assert ssh_declared.banner == ssh_projected.banner_text == "Authorised access only"
    print(f"SSHD: {ssh_projected.allow[0]}, inactivity timeout {ssh_projected.inactivity_timeout} seconds, banner carried as text")


def inspect_https(document: Document) -> None:
    https_declared = document.at("/Common/managementHttps")
    assert isinstance(https_declared, onboarding.Httpd)
    # Do the same for the HTTPS service.
    https_projected = https_declared.object
    assert isinstance(https_projected, sys.Httpd)
    assert https_projected.allow == https_declared.allow and https_projected.allow is not None
    assert str(https_projected.allow[0]) == "192.0.2.0/24"
    assert https_projected.auth_pam_idle_timeout == https_declared.auth_pam_idle_timeout == 600
    assert https_projected.max_clients == https_declared.max_clients == 16
    print(f"HTTPD: {https_projected.allow[0]}, PAM idle timeout {https_projected.auth_pam_idle_timeout} seconds, max clients {https_projected.max_clients}")


def inspect_defaults(document: Document) -> None:
    ssh = document.at("/Common/managementSsh")
    https = document.at("/Common/managementHttps")
    assert isinstance(ssh, onboarding.Sshd) and isinstance(https, onboarding.Httpd)
    # The declaration gives the defaults of its schema.
    assert ssh.inactivity_timeout == 0
    assert (https.allow, https.auth_pam_idle_timeout, https.max_clients) == ("all", 1200, 10)
    projected = https.object
    try:
        # The native object does not have a value that the declaration does not set.
        _ = projected.auth_pam_idle_timeout
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Declaration defaults: SSH idle {ssh.inactivity_timeout}, HTTPS idle {https.auth_pam_idle_timeout}; projection {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit the implicit HTTPS timeout")


if __name__ == "__main__":
    # Read each declaration and check it against the schema. This connects to no device.
    explicit = onboarding.parse(configuration(explicit=True))
    assert not explicit.findings
    inspect_ssh(explicit)
    inspect_https(explicit)
    omitted = onboarding.parse(configuration(explicit=False))
    assert not omitted.findings
    inspect_defaults(omitted)
