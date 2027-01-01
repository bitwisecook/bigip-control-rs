# SPDX-License-Identifier: MIT

"""Read analytics collection options and a publisher reference from a declaration."""

from bigip_control.document import DeviceLink, onboarding
from bigip_control.errors import NotLoadedError
from bigip_control.model import security

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "review": {
            "class": "SecurityAnalytics",
            "collectDnsStatsEnabled": True,
            "collectFirewallAclStatsEnabled": True,
            "collectedStatsExternalLoggingEnabled": False,
            "aclRules": {"collectClientIpEnabled": False, "collectClientPortEnabled": False},
            "dns": {"collectClientIpEnabled": False, "collectDestinationIpEnabled": False},
            "dosL2L4": {"collectClientIpEnabled": False, "collectDestinationGeoEnabled": False},
            "l3L4Errors": {"collectClientIpEnabled": False, "collectDestinationIpEnabled": False},
            "publisher": "/Common/reviewPublisher",
        },
    },
}


def inspect_acl(analytics: onboarding.SecurityAnalytics) -> None:
    # Each group of statistics has its own switches. An address that is not collected is not in
    # the reports.
    acl = analytics.acl_rules
    assert isinstance(acl, onboarding.SecurityAnalyticsAclRules)
    assert acl.collect_client_ip_enabled is False
    assert acl.collect_client_port_enabled is False
    print(f"ACL analytics: client IP {acl.collect_client_ip_enabled}, client port {acl.collect_client_port_enabled}")


def inspect_dns(analytics: onboarding.SecurityAnalytics) -> None:
    dns = analytics.dns
    assert isinstance(dns, onboarding.SecurityAnalyticsDns)
    assert dns.collect_client_ip_enabled is False
    assert dns.collect_destination_ip_enabled is False
    print(f"DNS analytics: client IP {dns.collect_client_ip_enabled}, destination IP {dns.collect_destination_ip_enabled}")


def inspect_dos(analytics: onboarding.SecurityAnalytics) -> None:
    dos = analytics.dos_l2_l4
    assert isinstance(dos, onboarding.SecurityAnalyticsDosL2L4)
    assert dos.collect_client_ip_enabled is False
    assert dos.collect_destination_geo_enabled is False
    print(f"DoS analytics: client IP {dos.collect_client_ip_enabled}, destination geography {dos.collect_destination_geo_enabled}")


def inspect_errors(analytics: onboarding.SecurityAnalytics) -> None:
    # The errors of layers 3 and 4 have the same switches.
    errors = analytics.l3_l4_errors
    assert isinstance(errors, onboarding.SecurityAnalyticsL3L4Errors)
    assert errors.collect_client_ip_enabled is False
    assert errors.collect_destination_ip_enabled is False
    print(f"Error analytics: client IP {errors.collect_client_ip_enabled}, destination IP {errors.collect_destination_ip_enabled}")


def inspect_projection(analytics: onboarding.SecurityAnalytics) -> security.AnalyticsSettings:
    assert analytics.collect_dns_stats_enabled is True
    assert analytics.collect_firewall_acl_stats_enabled is True
    assert analytics.collected_stats_external_logging_enabled is False
    # The native object has the same values with other names.
    native = analytics.object
    assert isinstance(native, security.AnalyticsSettings)
    assert native.dns_collect_stats == native.fw_acl_collect_stats == "enabled"
    assert native.collected_stats_external_logging is False
    print(f"Projected collection: DNS {native.dns_collect_stats}, ACL {native.fw_acl_collect_stats}, external logging {native.collected_stats_external_logging}")
    return native


def inspect_publisher(analytics: onboarding.SecurityAnalytics, native: security.AnalyticsSettings) -> None:
    publisher = analytics.publisher
    assert isinstance(publisher, DeviceLink)
    assert publisher.kinds == ("sys/log-config/publisher",)
    # The publisher sends the statistics to another system. It is on the device, so the link has
    # only its name.
    link = native.links.publisher
    assert link.name == publisher.path and link.reason == "not-loaded"
    try:
        _ = native.publisher
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"Publisher {link.name}: {error.code}")
    else:
        raise AssertionError("Expected the fixture publisher reference to be unloaded")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    analytics = document.at("/Common/review")
    assert isinstance(analytics, onboarding.SecurityAnalytics)
    inspect_acl(analytics)
    inspect_dns(analytics)
    inspect_dos(analytics)
    inspect_errors(analytics)
    native = inspect_projection(analytics)
    inspect_publisher(analytics, native)
