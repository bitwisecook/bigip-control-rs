# SPDX-License-Identifier: MIT

"""Read device reports through a local exchange with no network access."""

import asyncio
import json

from bigip_control import Access, BaselineReadiness, Connection, DeviceIdentity, LicenseStatus, RestDriver
from bigip_control.adaptor import Adaptor, AsyncAdaptor, Device
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

ACCOUNT = "fixture-reader"


# This carrier gives the state of the device, as iControl REST does. It also keeps each request.
class Reports(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.fixture = FixtureDevice.with_pool("/P/web", [("/P/node:80", 1)]).verified()
        self.fixture.add_user(ACCOUNT, "tmsh", "P", "operator")
        self.requests: list[tuple[str, str]] = []

    def send(self, request: Request) -> Response:
        self.requests.append((request.method, request.target))
        assert request.method == "GET"
        fields = {
            "/mgmt/tm/sys/mcp-state": {"phase": "running"},
            "/mgmt/tm/sys/ready": {"configReady": "yes", "licenseReady": "no"},
            "/mgmt/tm/sys/license": {"licensedVersion": "21.1.0", "licenseEndDate": "2027/01/06"},
        }.get(request.target)
        if fields is None:
            return self.fixture.send(request)
        entries = {name: {"description": value} for name, value in fields.items()}
        return Response(200, (), json.dumps({"entries": {
            f"https://localhost{request.target}/0": {"nestedStats": {"entries": entries}},
        }}).encode())


def read_identity(device: Device) -> None:
    # Read the version and the build of BIG-IP.
    report: DeviceIdentity = device.identity()
    assert (report.version, report.build) == ("21.1.0.4", "0.0.3")
    print(f"Version: {report.version}; build {report.build}")


def read_access(device: Device) -> None:
    # Read the role of the account in each partition. This account can see only the partition `P`.
    report: Access | None = device.access()
    assert report is not None and (report.account, report.shell) == (ACCOUNT, "tmsh")
    assert report.roles == {"P": "operator"} and not report.sees_all_partitions
    print(f"Access: {report.account}; P role {report.roles['P']}; all partitions {report.sees_all_partitions}")


def read_licence(device: Device) -> None:
    # Read the licence. A value that the device did not give is `None`.
    report: LicenseStatus = device.license_status()
    assert (report.licensed_version, report.license_end_date) == ("21.1.0", "2027/01/06")
    assert report.platform_id is None and report.service_check_date is None
    print(f"Licence: version {report.licensed_version}; ends {report.license_end_date}; platform {report.platform_id}")


def show_readiness(report: BaselineReadiness, label: str) -> None:
    assert report.mcp_phase == "running" and report.config is True and report.configuration_ready
    assert report.license is False and report.provision is None
    # The configuration is ready, and the licence is not. The state of the modules is unknown,
    # because this account cannot read it.
    print(f"{label}: configuration {report.config}; licence {report.license}; provisioning {report.provision}")


def read_sync() -> None:
    reports = Reports()
    connection = Connection.exchange(reports).with_account(ACCOUNT)
    # Each read sends its own requests, and no read changes the device.
    with Adaptor.open({"edge": RestDriver(connection)}) as adaptor:
        device = adaptor.device("edge")
        read_identity(device)
        read_access(device)
        read_licence(device)
        show_readiness(device.baseline_readiness(), "Blocking")
    assert len(reports.requests) == 5 and reports.fixture.commits == 0


async def read_async() -> None:
    reports = Reports()
    connection = Connection.exchange(reports).with_account(ACCOUNT)
    async with AsyncAdaptor.open({"edge": RestDriver(connection)}) as adaptor:
        device = adaptor.device("edge")
        # The adaptor for asyncio gives the same report.
        report: BaselineReadiness = await device.baseline_readiness()
        show_readiness(report, "Awaited")
    assert len(reports.requests) == 2 and reports.fixture.commits == 0


if __name__ == "__main__":
    read_sync()
    asyncio.run(read_async())
