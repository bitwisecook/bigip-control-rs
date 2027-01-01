# SPDX-License-Identifier: MIT

"""Inspect saved telemetry profile settings with the archive driver."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile netflow /Common/reviewFlowRecords {
    netflow-version version-9
    sampling-rate 100
}
ltm profile request-log /Common/reviewRequestLogging {
    log-request-logging-errors yes
    log-response-by-default no
    log-response-logging-errors enabled
}
ltm profile statistics /Common/reviewCounters {
    field1 eligible_requests
    field2 completed_requests
}
ltm profile tcp-analytics /Common/reviewTcpAnalytics {
    collect-country enabled
    collect-city disabled
    collect-nexthop enabled
}
"""


def inspect_netflow(device: Device) -> None:
    # A NetFlow profile sends records of the connections to a collector.
    key = device.key(ltm.ProfileNetflow, "/Common/reviewFlowRecords")
    profile = device.load(keys=[key]).get(key)
    assert isinstance(profile, ltm.ProfileNetflow)
    assert profile.netflow_version == ltm.ProfileNetflowNetflowVersion.VERSION_9
    assert profile.sampling_rate == 100
    print(f"NetFlow: {profile.netflow_version}, sampling rate {profile.sampling_rate}")


def inspect_request_log(device: Device) -> None:
    # A request log profile writes a line for an HTTP request, a response, or an error of the
    # logging.
    key = device.key(ltm.ProfileRequestLog, "/Common/reviewRequestLogging")
    profile = device.load(keys=[key]).get(key)
    assert isinstance(profile, ltm.ProfileRequestLog)
    assert profile.log_response_by_default is False
    assert profile.log_request_logging_errors is True and profile.log_response_logging_errors is True
    print(
        f"Request log: response default {profile.log_response_by_default}, "
        f"request logging errors {profile.log_request_logging_errors}, "
        f"response logging errors {profile.log_response_logging_errors}"
    )


def inspect_statistics(device: Device) -> None:
    # A statistics profile gives names to counters. An iRule can then add to them.
    key = device.key(ltm.ProfileStatistics, "/Common/reviewCounters")
    profile = device.load(keys=[key]).get(key)
    assert isinstance(profile, ltm.ProfileStatistics)
    assert (profile.field1, profile.field2) == ("eligible_requests", "completed_requests")
    print(f"Statistics field names: {profile.field1}, {profile.field2}")


def inspect_tcp_analytics(device: Device) -> None:
    # Each of these switches adds one value to the TCP statistics, for example the country of the
    # client.
    key = device.key(ltm.ProfileTcpAnalytics, "/Common/reviewTcpAnalytics")
    profile = device.load(keys=[key]).get(key)
    assert isinstance(profile, ltm.ProfileTcpAnalytics)
    assert profile.collect_country is True
    assert profile.collect_city is False
    assert profile.collect_nexthop is True
    print(
        f"TCP analytics dimensions: country {profile.collect_country}, "
        f"city {profile.collect_city}, next hop {profile.collect_nexthop}"
    )


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "telemetry-profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_netflow(device)
            inspect_request_log(device)
            inspect_statistics(device)
            inspect_tcp_analytics(device)
