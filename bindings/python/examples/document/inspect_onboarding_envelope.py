# SPDX-License-Identifier: MIT

"""Read an onboarding envelope, local projection and response-shaped fixture."""

from bigip_control.document import onboarding
from bigip_control.model import sys

DEVICE = {
    "class": "Device", "schemaVersion": "1.47.0", "async": True,
    "controls": {"dryRun": True, "trace": False, "traceResponse": False, "userAgent": "local-reference-example"},
    "Common": {"class": "Tenant", "clock": {"class": "NTP", "servers": ["time.example.test"], "timezone": "UTC"}},
}
REQUEST = {"class": "DO", "targetHost": "device.example.test", "targetPort": 443, "targetTimeout": 45, "declaration": DEVICE}
RESPONSE_FIXTURE = {
    **REQUEST,
    "declaration": {**DEVICE, "result": {"code": "OK", "message": "Fixture response"}},
}


def inspect_envelope(wrapper: onboarding.Do) -> onboarding.Device:
    assert (wrapper.target_host, wrapper.target_port, wrapper.target_timeout) == ("device.example.test", 443, 45)
    # The envelope tells where to send the declaration. The declaration is inside it.
    device = wrapper.declaration
    assert isinstance(device, onboarding.Device)
    # Show the native objects that the declaration makes.
    view = wrapper.view
    ntp = view.all(sys.Ntp)[""]
    assert isinstance(ntp, sys.Ntp) and ntp.timezone == "UTC"
    print(f"Envelope: {wrapper.target_host}:{wrapper.target_port}, requested timeout {wrapper.target_timeout} s; projected NTP zone {ntp.timezone}")
    return device


def inspect_controls(device: onboarding.Device) -> None:
    # These flags ask for a task, and for a dry run that changes nothing.
    controls = device.controls
    assert isinstance(controls, onboarding.DeviceControls)
    assert device.async_ is True and controls.dry_run is True
    assert controls.trace is False and controls.trace_response is False
    assert controls.user_agent == "local-reference-example"
    assert device.result is None
    print(f"Request flags: async {device.async_}, dry run {controls.dry_run}, trace {controls.trace}, trace response {controls.trace_response}")


def inspect_result() -> None:
    # The device puts a result in its reply. A request must not have one, so the library reports
    # it.
    response = onboarding.parse(RESPONSE_FIXTURE)
    (finding,) = response.findings
    assert finding.rule == "read_only" and finding.path == "/declaration/result"
    wrapper = response.root
    assert isinstance(wrapper, onboarding.Do)
    result = wrapper.declaration.result
    assert isinstance(result, onboarding.DeviceResult)
    assert result.code == onboarding.DeviceResultCode.OK and result.message == "Fixture response"
    print(f"Response-shaped fixture: {result.code}, {result.message}; {finding.rule} at {finding.path}")


if __name__ == "__main__":
    # Read the request and check it against the schema. This connects to no device.
    request = onboarding.parse(REQUEST)
    assert not request.findings
    wrapper = request.root
    assert isinstance(wrapper, onboarding.Do)
    inspect_controls(inspect_envelope(wrapper))
    inspect_result()
