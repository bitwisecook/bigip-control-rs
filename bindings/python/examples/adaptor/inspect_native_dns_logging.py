# SPDX-License-Identifier: MIT

"""Inspect the DNS logging controls and publisher in a local SCF."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm, sys

CONFIGURATION = """
sys log-config publisher /Common/reviewDnsPublisher {
    description "Synthetic DNS log publisher"
}
ltm profile dns-logging /Common/reviewDnsLogging {
    enable-query-logging yes
    enable-response-logging no
    include-query-id yes
    include-source no
    log-publisher /Common/reviewDnsPublisher
}
ltm profile dns /Common/reviewDns {
    enable-logging yes
    log-profile /Common/reviewDnsLogging
}
"""


def inspect_dns_log_settings(device: Device) -> None:
    # The DNS profile switches the logging on, and names the logging profile.
    key = device.key(ltm.ProfileDns, "/Common/reviewDns")
    view = device.load(keys=[key])
    dns = view.get(key)
    assert isinstance(dns, ltm.ProfileDns) and dns.enable_logging is True
    dns_links = dns.links
    selection = dns_links.log_profile
    assert selection.name == "/Common/reviewDnsLogging" and selection.reason == "not-loaded"
    # Follow the link. The logging profile tells which parts go into each log line.
    followed_view = device.load(keys=[key], follow=["log-profile"])
    followed = followed_view.get(key)
    logging_result = followed.links.log_profile
    logging = logging_result.get()
    assert isinstance(logging, ltm.ProfileDnsLogging)
    assert logging.enable_query_logging is True and logging.enable_response_logging is False
    assert logging.include_query_id is True and logging.include_source is False
    print(
        f"DNS profile {dns.name}: logging enabled, {selection.name} was {selection.reason}"
    )
    print(
        f"DNS log settings: queries {logging.enable_query_logging}, responses {logging.enable_response_logging}, "
        f"query ID {logging.include_query_id}, source {logging.include_source}"
    )


def inspect_dns_log_publisher(device: Device) -> None:
    # The logging profile names a publisher, which sends the lines to their destinations.
    key = device.key(ltm.ProfileDnsLogging, "/Common/reviewDnsLogging")
    view = device.load(keys=[key])
    logging = view.get(key)
    logging_links = logging.links
    link = logging_links.log_publisher
    assert link.name == "/Common/reviewDnsPublisher" and link.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["log-publisher"])
    loaded = followed_view.get(key)
    publisher_result = loaded.links.log_publisher
    publisher = publisher_result.get()
    assert isinstance(publisher, sys.LogConfigPublisher)
    assert publisher.description == "Synthetic DNS log publisher"
    print(f"DNS log publisher {link.name}: {link.reason} before follow, {publisher.description}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "dns-logging.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_dns_log_settings(device)
            inspect_dns_log_publisher(device)
