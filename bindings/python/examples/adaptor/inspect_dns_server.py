# SPDX-License-Identifier: MIT

"""Inspect saved DNS server entries and locate their configured data centre."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import addresses, gtm

SERVER = "/Common/edge"
DATA_CENTRE = "/Common/west"
CONFIGURATION = """
gtm datacenter /Common/west {
    description "Example west data centre"
    location "West"
    prober-preference pool
    prober-pool /Common/west-probes
}
gtm prober-pool /Common/west-probes {
    load-balancing-mode round-robin
    members {
        /Common/probe-alpha {
            disabled
            order 1
        }
        /Common/probe-beta {
            enabled
            order 0
        }
    }
}
gtm server /Common/edge {
    datacenter /Common/west
    devices {
        edge-one {
            addresses {
                192.0.2.101 { }
                192.0.2.102 { }
            }
        }
        edge-two {
            addresses {
                192.0.2.103 {
                    translation 198.51.100.3
                }
            }
        }
    }
    virtual-servers {
        /Common/checkout {
            destination 192.0.2.80:443
            explicit-link-name /Common/edge-link
        }
    }
}
"""


def inspect_server(device: Device) -> gtm.Server:
    view = device.load(gtm.Server, SERVER, follow=[])
    server = view.get(gtm.Server, SERVER)
    assert isinstance(server, gtm.Server)
    links = server.links
    assert isinstance(links, gtm.ServerLinks)
    # The server names its data centre. The view does not have that object yet.
    link = links.datacenter
    assert link.name == DATA_CENTRE and link.reason == "not-loaded"
    print(f"DNS server {server.name}: data centre {link.name} ({link.reason})")
    return server


def inspect_devices(server: gtm.Server) -> None:
    # Each device of the server has its own addresses. The library cannot read the second entry,
    # because it has translated addresses. Its state is "unread", and the addresses are not
    # guessed.
    plain = server.devices["edge-one"]
    translated = server.devices["edge-two"]
    assert isinstance(plain, gtm.ServerDevice)
    assert isinstance(translated, gtm.ServerDevice)
    assert plain.field_state("addresses").state == "known"
    assert plain.addresses == "192.0.2.101 192.0.2.102"
    state = translated.field_state("addresses")
    assert state.state == "unread"
    print(f"Device {plain.name}: {plain.addresses}")
    print(f"Device {translated.name}: addresses {state.state}")


def inspect_virtual_server(server: gtm.Server) -> None:
    # A virtual server entry gives the address that goes into a DNS answer, and the link that it
    # uses.
    virtual = server.virtual_servers["/Common/checkout"]
    assert isinstance(virtual, gtm.ServerVirtualServer)
    destination = virtual.destination
    assert isinstance(destination, addresses.IPv4Destination)
    assert destination.port == 443
    assert str(destination) == "192.0.2.80:443"
    links = virtual.links
    assert isinstance(links, gtm.ServerVirtualServerLinks)
    link = links.explicit_link_name
    assert link.name == "/Common/edge-link" and link.reason == "not-loaded"
    print(f"Virtual server {virtual.name}: {destination}; link {link.name} ({link.reason})")


def inspect_data_centre(device: Device) -> None:
    # Load the server again and follow the link. The view now has the data centre too.
    view = device.load(gtm.Server, SERVER, follow=["datacenter"])
    server = view.get(gtm.Server, SERVER)
    assert server is not None
    centre = server.datacenter
    assert isinstance(centre, gtm.Datacenter)
    assert centre.name == DATA_CENTRE and server.links.datacenter.reason is None
    assert centre.location == "West"
    print(f"Loaded data centre {centre.name}: {centre.location}")



def inspect_probe_preference(device: Device) -> None:
    # The data centre tells which devices do the probes of its servers.
    view = device.load(gtm.Datacenter, DATA_CENTRE, follow=[])
    centre = view.get(gtm.Datacenter, DATA_CENTRE)
    assert isinstance(centre, gtm.Datacenter)
    assert centre.prober_preference == gtm.DatacenterProberPreference.POOL
    links = centre.links
    assert isinstance(links, gtm.DatacenterLinks)
    link = links.prober_pool
    assert link.name == "/Common/west-probes" and link.reason == "not-loaded"
    print(f"Data centre {centre.name}: preference {centre.prober_preference}; pool {link.name} ({link.reason})")


def inspect_prober_pool(device: Device) -> gtm.ProberPool:
    # Follow the link to the pool of probe devices.
    view = device.load(gtm.Datacenter, DATA_CENTRE, follow=["prober-pool"])
    centre = view.get(gtm.Datacenter, DATA_CENTRE)
    assert centre is not None
    pool = centre.prober_pool
    assert isinstance(pool, gtm.ProberPool)
    assert centre.links.prober_pool.reason is None
    assert pool.load_balancing_mode == gtm.ProberPoolLoadBalancingMode.ROUND_ROBIN
    print(f"Loaded prober pool {pool.name}: mode {pool.load_balancing_mode}")
    return pool


def inspect_probe_members(pool: gtm.ProberPool) -> None:
    # Sort the members by their configured order. A disabled member is in the list too.
    entries = []
    for member in pool.members.values():
        assert isinstance(member, gtm.ProberPoolMember)
        assert member.order is not None and member.enabled is not None
        entries.append((member.order, member.name, member.enabled))
    ordered = sorted(entries)
    assert ordered == [(0, "/Common/probe-beta", True), (1, "/Common/probe-alpha", False)]
    for order, name, enabled in ordered:
        print(f"Prober member {order}: {name}, configured enabled {enabled}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe-settings", action="store_true", help="inspect configured prober selection")
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "dns-server.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.probe_settings:
                inspect_probe_preference(device)
                pool = inspect_prober_pool(device)
                inspect_probe_members(pool)
            else:
                server = inspect_server(device)
                inspect_devices(server)
                inspect_virtual_server(server)
                inspect_data_centre(device)
