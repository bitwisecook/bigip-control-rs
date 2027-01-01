# SPDX-License-Identifier: MIT

"""Read saved logging filters and transport references from a local SCF."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm, sys

CONFIGURATION = """
sys log-config filter /Common/audit-filter {
    level notice
    source all
    publisher /Common/audit-publisher
}
sys log-config publisher /Common/audit-publisher {
    description "Audit publisher"
}
sys log-config destination remote-syslog /Common/remote-syslog {
    default-facility local4
    default-severity info
    format rfc5424
    remote-high-speed-log /Common/transport
}
sys log-config destination remote-high-speed-log /Common/transport {
    pool-name /Common/collectors
    protocol tcp
    distribution adaptive
}
ltm pool /Common/collectors {
    description "Saved collectors"
}
"""


def inspect_filter(device: Device) -> None:
    key = device.key(sys.LogConfigFilter, "/Common/audit-filter")
    # A filter selects messages by their level and their source, and gives them to a publisher.
    log_filter = device.load(keys=[key]).get(key)
    assert isinstance(log_filter, sys.LogConfigFilter)
    assert log_filter.level == sys.LogConfigFilterLevel.NOTICE and log_filter.source == sys.LogConfigFilterSource.ALL
    links = log_filter.links
    assert isinstance(links, sys.LogConfigFilterLinks)
    named = links.publisher
    assert named.name == "/Common/audit-publisher" and named.reason == "not-loaded"
    # Load again and follow the link to the publisher.
    loaded = device.load(keys=[key], follow=["publisher"]).get(key)
    assert isinstance(loaded, sys.LogConfigFilter)
    publisher = loaded.publisher
    assert isinstance(publisher, sys.LogConfigPublisher)
    assert publisher.name == named.name and publisher.description == "Audit publisher"
    print(f"Filter: {log_filter.level}, source {log_filter.source}; publisher {publisher.name} ({publisher.description})")


def inspect_syslog(device: Device) -> sys.LogConfigDestinationRemoteHighSpeedLog:
    key = device.key(sys.LogConfigDestinationRemoteSyslog, "/Common/remote-syslog")
    # This destination writes each message in the syslog format. It then uses another destination
    # to send it.
    syslog = device.load(keys=[key]).get(key)
    assert isinstance(syslog, sys.LogConfigDestinationRemoteSyslog)
    assert syslog.format == sys.LogConfigDestinationRemoteSyslogFormat.RFC5424
    assert syslog.default_facility == sys.LogConfigDestinationRemoteSyslogDefaultFacility.LOCAL4
    assert syslog.default_severity == sys.LogConfigDestinationRemoteSyslogDefaultSeverity.INFO
    links = syslog.links
    assert isinstance(links, sys.LogConfigDestinationRemoteSyslogLinks)
    named = links.remote_high_speed_log
    assert named.name == "/Common/transport" and named.reason == "not-loaded"
    loaded = device.load(keys=[key], follow=["remote-high-speed-log"]).get(key)
    assert isinstance(loaded, sys.LogConfigDestinationRemoteSyslog)
    transport = loaded.remote_high_speed_log
    assert isinstance(transport, sys.LogConfigDestinationRemoteHighSpeedLog)
    print(f"Syslog: {syslog.format}, {syslog.default_facility}, {syslog.default_severity}; transport {transport.name}")
    return transport


def inspect_transport(device: Device, transport: sys.LogConfigDestinationRemoteHighSpeedLog) -> None:
    assert transport.protocol == sys.LogConfigDestinationRemoteHighSpeedLogProtocol.TCP
    assert transport.distribution == sys.LogConfigDestinationRemoteHighSpeedLogDistribution.ADAPTIVE
    key = device.key(sys.LogConfigDestinationRemoteHighSpeedLog, transport.name)
    # That destination sends the messages to a pool of log servers.
    shallow = device.load(keys=[key]).get(key)
    assert isinstance(shallow, sys.LogConfigDestinationRemoteHighSpeedLog)
    links = shallow.links
    assert isinstance(links, sys.LogConfigDestinationRemoteHighSpeedLogLinks)
    named = links.pool_name
    assert named.name == "/Common/collectors" and named.reason == "not-loaded"
    loaded = device.load(keys=[key], follow=["pool-name"]).get(key)
    assert isinstance(loaded, sys.LogConfigDestinationRemoteHighSpeedLog)
    collectors = loaded.pool_name
    assert isinstance(collectors, ltm.Pool) and collectors.name == named.name
    print(f"Transport: {transport.protocol}, {transport.distribution}; collector pool {collectors.name}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "logging.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_filter(device)
            transport = inspect_syslog(device)
            inspect_transport(device, transport)
