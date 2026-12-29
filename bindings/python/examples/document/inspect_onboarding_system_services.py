# SPDX-License-Identifier: MIT

"""Inspect declared management settings and their native projections."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.model import net, sys

SAMPLE = {
    "class": "Device",
    "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "nameServices": {
            "class": "DNS",
            "nameServers": ["192.0.2.53", "192.0.2.59"],
            "search": ["svc.example.test"],
        },
        "timeServices": {
            "class": "NTP",
            "servers": ["time.example.test", "time2.example.test"],
            "timezone": "UTC",
        },
        "systemSettings": {
            "class": "System",
            "hostname": "review.example.test",
            "autoPhonehome": False,
            "autoCheck": False,
        },
        "serviceResolver": {
            "class": "DNS_Resolver",
            "routeDomain": "0",
            "answerDefaultZones": True,
            "forwardZones": [
                {"name": "svc.example.test", "nameservers": ["192.0.2.54", "192.0.2.55"]},
            ],
        },
    },
}


def read_system(document: Document) -> None:
    system = document.at("/Common/systemSettings")
    assert isinstance(system, onboarding.System)
    assert not system.auto_check and not system.auto_phonehome
    settings = system.object
    assert isinstance(settings, sys.GlobalSettings)
    assert settings.hostname == system.hostname == "review.example.test"
    print(f"Projected hostname: {settings.hostname}")
    (updates,) = (item for item in system.native_objects if isinstance(item, sys.SoftwareUpdate))
    assert updates.auto_check == sys.SoftwareUpdateAutoCheck.DISABLED
    assert updates.auto_phonehome == sys.SoftwareUpdateAutoPhonehome.DISABLED
    print(f"Projected updates: check {updates.auto_check}; phone-home {updates.auto_phonehome}")


def read_name_service(document: Document) -> None:
    dns = document.at("/Common/nameServices")
    assert isinstance(dns, onboarding.Dns) and dns.name_servers is not None
    native_dns = dns.object
    assert isinstance(native_dns, sys.Dns) and native_dns.name == ""
    assert native_dns.name_servers is not None
    names = tuple(str(address) for address in native_dns.name_servers)
    assert names == tuple(str(address) for address in dns.name_servers)
    assert native_dns.search == dns.search == ("svc.example.test",)
    print(f"Projected management DNS: {', '.join(names)}; search {native_dns.search[0]}")


def read_time_service(document: Document) -> None:
    ntp = document.at("/Common/timeServices")
    assert isinstance(ntp, onboarding.Ntp)
    native_ntp = ntp.object
    assert isinstance(native_ntp, sys.Ntp) and native_ntp.name == ""
    assert native_ntp.servers is not None and native_ntp.servers == ntp.servers
    assert native_ntp.timezone == ntp.timezone == "UTC"
    print(f"Projected NTP: {', '.join(native_ntp.servers)}; zone {native_ntp.timezone}")


def read_forward_zones(document: Document) -> onboarding.DnsResolver:
    resolver = document.at("/Common/serviceResolver")
    assert isinstance(resolver, onboarding.DnsResolver)
    assert resolver.forward_zones is not None
    (zone,) = resolver.forward_zones
    assert isinstance(zone, onboarding.DnsResolverForwardZones)
    assert zone.name == "svc.example.test" and zone.nameservers == ("192.0.2.54", "192.0.2.55")
    print(f"Declared forward zone {zone.name}: {', '.join(zone.nameservers)}")
    return resolver


def read_resolver_projection(resolver: onboarding.DnsResolver) -> None:
    domain = resolver.route_domain
    assert isinstance(domain, DeviceLink) and domain.path == "/Common/0"
    native_resolver = resolver.object
    assert isinstance(native_resolver, net.DnsResolver) and native_resolver.answer_default_zones is True
    links = native_resolver.links
    assert isinstance(links, net.DnsResolverLinks)
    link = links.route_domain
    assert link.name == domain.path and link.reason == "not-loaded"
    print(f"Projected resolver {native_resolver.name}: route domain {link.name} ({link.reason})")


if __name__ == "__main__":
    document = onboarding.parse(SAMPLE)
    assert not document.findings
    read_system(document)
    read_name_service(document)
    read_time_service(document)
    read_resolver_projection(read_forward_zones(document))
