# SPDX-License-Identifier: MIT

"""Inspect a saved DNS listener and the settings of its named DNS profile."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import gtm, ltm

LISTENER = "/Common/review-dns"
PROFILE = "/Common/review-dns-profile"
CONFIGURATION = """
net vlan /Common/dns-clients {
    tag 230
}
ltm pool /Common/forward-resolvers {
    description "Example DNS forwarding pool"
}
ltm profile dns /Common/review-dns-profile {
    defaults-from /Common/dns-base
    enable-gtm yes
    unhandled-query-action allow
}
gtm listener /Common/review-dns {
    address 192.0.2.53
    port 53
    ip-protocol udp
    pool /Common/forward-resolvers
    profiles {
        /Common/review-dns-profile { context all }
        /Common/udp { context clientside }
    }
    vlans-enabled
    vlans { /Common/dns-clients }
}
"""


def inspect_listener(device: Device) -> gtm.Listener:
    # Load only the listener. The empty `follow` list loads no other object.
    view = device.load(gtm.Listener, LISTENER, follow=[])
    listener = view.get(gtm.Listener, LISTENER)
    assert isinstance(listener, gtm.Listener)
    assert listener.ip_protocol == gtm.ListenerIpProtocol.UDP
    assert str(listener.address) == "192.0.2.53" and listener.port == 53
    assert listener.vlans_enabled is True
    assert listener.vlans.names == ("/Common/dns-clients",)
    print(f"Listener: {listener.address}:{listener.port} {listener.ip_protocol}; VLAN {listener.vlans.names[0]}")
    # The listener names a pool and a VLAN. The view has the names, but not these objects.
    links = listener.links
    assert isinstance(links, gtm.ListenerLinks)
    pool = links.pool
    assert pool.name == "/Common/forward-resolvers" and pool.reason == "not-loaded"
    (vlan,) = links.vlans
    assert vlan.name == "/Common/dns-clients" and vlan.reason == "not-loaded"
    print(f"Forwarding pool: {pool.name} ({pool.reason}); VLAN target: {vlan.reason}")
    return listener


def inspect_attachments(listener: gtm.Listener) -> str:
    # A listener can have a profile on one side or on both sides of a connection.
    dns = listener.profiles[PROFILE]
    udp = listener.profiles["/Common/udp"]
    assert isinstance(dns, gtm.ListenerProfile)
    assert isinstance(udp, gtm.ListenerProfile)
    assert dns.context == gtm.ListenerProfileContext.ALL
    assert udp.context == gtm.ListenerProfileContext.CLIENTSIDE
    print(f"Profile attachments: {dns.name} {dns.context}; {udp.name} {udp.context}")
    return dns.name


def inspect_profile(device: Device, name: str) -> None:
    # Load the DNS profile by the name from the listener.
    view = device.load(ltm.ProfileDns, name, follow=[])
    profile = view.get(ltm.ProfileDns, name)
    assert isinstance(profile, ltm.ProfileDns)
    assert profile.enable_gtm is True
    assert profile.unhandled_query_action == ltm.ProfileDnsUnhandledQueryAction.ALLOW
    print(f"DNS profile: GTM enabled; unhandled query action {profile.unhandled_query_action}")
    links = profile.links
    assert isinstance(links, ltm.ProfileDnsLinks)
    # A profile takes the values that it does not set from its parent.
    parent = links.defaults_from
    assert parent.name == "/Common/dns-base" and parent.reason == "not-loaded"
    print(f"DNS profile parent: {parent.name} ({parent.reason})")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "dns-listener.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            listener = inspect_listener(device)
            profile_name = inspect_attachments(listener)
            inspect_profile(device, profile_name)
