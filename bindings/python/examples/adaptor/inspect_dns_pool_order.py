# SPDX-License-Identifier: MIT

"""Inspect saved Wide IP pool and member placement in a local SCF."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import gtm

# A Wide IP with one pool, and that pool with two members.
CONFIGURATION = """
gtm wideip a /Common/checkout.example.test {
    pool-lb-mode ratio
    pools {
        /Common/checkout-dns {
            order 0
            ratio 3
        }
    }
}
gtm pool a /Common/checkout-dns {
    ttl 45
    load-balancing-mode round-robin
    members {
        /Common/edge:checkout {
            member-order 0
            ratio 2
        }
        /Common/edge:backup {
            member-order 1
            ratio 5
        }
    }
}
"""


# The same DNS name for IPv6, and an alias name.
RECORD_TYPES = """
gtm wideip aaaa /Common/checkout.example.test {
    pool-lb-mode ratio
    pools {
        /Common/checkout-v6 {
            order 0
            ratio 3
        }
    }
}
gtm pool aaaa /Common/checkout-v6 {
    ttl 45
    load-balancing-mode round-robin
    members {
        /Common/edge:checkout-v6 {
            member-order 0
            ratio 2
        }
    }
}
gtm wideip cname /Common/alias.example.test {
    pool-lb-mode global-availability
    pools {
        /Common/checkout-alias {
            order 0
            ratio 1
        }
    }
}
gtm pool cname /Common/checkout-alias {
    ttl 25
    load-balancing-mode round-robin
    members {
        checkout.example.test {
            member-order 0
            ratio 1
        }
    }
}
"""


# One Wide IP and one pool for each of the record types MX, SRV and NAPTR.
SERVICE_RECORDS = """
gtm wideip mx /Common/checkout.example.test {
    pool-lb-mode ratio
    pools {
        /Common/checkout-mail {
            order 0
            ratio 3
        }
    }
}
gtm pool mx /Common/checkout-mail {
    ttl 60
    load-balancing-mode round-robin
    members {
        mail.example.test {
            member-order 0
            ratio 2
        }
    }
}
gtm wideip srv /Common/_checkout._tcp.example.test {
    pool-lb-mode ratio
    pools {
        /Common/checkout-service {
            order 0
            ratio 2
        }
    }
}
gtm pool srv /Common/checkout-service {
    ttl 30
    load-balancing-mode round-robin
    members {
        service.example.test {
            member-order 0
            ratio 5
        }
    }
}
gtm wideip naptr /Common/checkout.example.test {
    pool-lb-mode ratio
    pools {
        /Common/checkout-discovery {
            order 0
            ratio 1
        }
    }
}
gtm pool naptr /Common/checkout-discovery {
    ttl 90
    load-balancing-mode round-robin
    members {
        discovery.example.test {
            member-order 0
            ratio 4
        }
    }
}
"""


WIDE_IP = "/Common/checkout.example.test"
POOL = "/Common/checkout-dns"


def inspect_wide_ip(device: Device) -> gtm.WideipAPool:
    # Load the Wide IP. Each entry of its pool list has its own order and ratio.
    view = device.load(gtm.WideipA, WIDE_IP)
    wide_ip = view.get(gtm.WideipA, WIDE_IP)
    assert wide_ip is not None and wide_ip.pool_lb_mode == gtm.WideipAPoolLbMode.RATIO
    entry = wide_ip.pools[POOL]
    assert isinstance(entry, gtm.WideipAPool)
    assert entry.order == 0 and entry.ratio == 3
    print(f"Wide IP A pool entry: {entry.name}, order {entry.order}, ratio {entry.ratio}")
    return entry


def inspect_dns_pool(device: Device, pool_name: str) -> gtm.PoolA:
    # Load the pool that the entry names. The TTL goes into the DNS answer.
    view = device.load(gtm.PoolA, pool_name)
    pool = view.get(gtm.PoolA, pool_name)
    assert pool is not None and pool.ttl == 45
    assert pool.load_balancing_mode == gtm.PoolALoadBalancingMode.ROUND_ROBIN
    print(f"DNS A pool: TTL {pool.ttl} s, mode {pool.load_balancing_mode}")
    return pool


def inspect_member(pool: gtm.PoolA) -> None:
    entries: list[tuple[int, str, int]] = []
    for member in pool.members.values():
        assert isinstance(member, gtm.PoolAMember)
        assert member.member_order is not None and member.ratio is not None
        entries.append((member.member_order, member.name, member.ratio))
    # The device uses the members in this order.
    ordered = sorted(entries)
    assert ordered == [(0, "/Common/edge:checkout", 2), (1, "/Common/edge:backup", 5)]
    for member_order, name, ratio in ordered:
        print(f"Member {member_order}: {name}, ratio {ratio}")


def inspect_ipv6_entry(device: Device) -> gtm.WideipAaaaPool:
    # A Wide IP has one object for each record type. The A object and the AAAA object can have the
    # same name.
    ipv4 = device.load(gtm.WideipA, WIDE_IP).get(gtm.WideipA, WIDE_IP)
    ipv6 = device.load(gtm.WideipAaaa, WIDE_IP).get(gtm.WideipAaaa, WIDE_IP)
    assert ipv4 is not None and ipv6 is not None and ipv4.name == ipv6.name
    assert tuple(ipv4.pools) == (POOL,)
    ipv6_entry, = ipv6.pools.values()
    assert isinstance(ipv6_entry, gtm.WideipAaaaPool)
    assert (ipv6_entry.name, ipv6_entry.order, ipv6_entry.ratio) == ("/Common/checkout-v6", 0, 3)
    print(f"Same DNS name: A pool {POOL}; AAAA pool {ipv6_entry.name}")
    return ipv6_entry


def inspect_ipv6_pool(device: Device, pool_name: str) -> None:
    # An AAAA pool has its own class, and its members have IPv6 addresses.
    view = device.load(gtm.PoolAaaa, pool_name)
    ipv6_pool = view.get(gtm.PoolAaaa, pool_name)
    assert ipv6_pool is not None and ipv6_pool.ttl == 45
    ipv6_member, = ipv6_pool.members.values()
    assert isinstance(ipv6_member, gtm.PoolAaaaMember)
    assert ipv6_member.name == "/Common/edge:checkout-v6"
    assert (ipv6_member.member_order, ipv6_member.ratio) == (0, 2)
    print(
        f"AAAA member {ipv6_member.member_order}: {ipv6_member.name}, "
        f"ratio {ipv6_member.ratio}; TTL {ipv6_pool.ttl} s"
    )


def inspect_alias_entry(device: Device) -> gtm.WideipCnamePool:
    alias_name = "/Common/alias.example.test"
    # The alias name uses the first pool that is available.
    view = device.load(gtm.WideipCname, alias_name)
    alias = view.get(gtm.WideipCname, alias_name)
    assert alias is not None
    assert alias.pool_lb_mode == gtm.WideipCnamePoolLbMode.GLOBAL_AVAILABILITY
    alias_entry, = alias.pools.values()
    assert isinstance(alias_entry, gtm.WideipCnamePool)
    assert (alias_entry.name, alias_entry.order, alias_entry.ratio) == ("/Common/checkout-alias", 0, 1)
    print(f"CNAME pool entry: {alias_entry.name}, order {alias_entry.order}")
    return alias_entry


def inspect_alias_pool(device: Device, pool_name: str) -> None:
    # The member of a CNAME pool is a DNS name, and not a virtual server.
    view = device.load(gtm.PoolCname, pool_name)
    alias_pool = view.get(gtm.PoolCname, pool_name)
    assert alias_pool is not None and alias_pool.ttl == 25
    alias_member, = alias_pool.members.values()
    assert isinstance(alias_member, gtm.PoolCnameMember)
    assert alias_member.name == "/Common/checkout.example.test"
    assert (alias_member.member_order, alias_member.ratio) == (0, 1)
    print(
        f"CNAME member {alias_member.member_order}: {alias_member.name}, "
        f"ratio {alias_member.ratio}; TTL {alias_pool.ttl} s"
    )



def inspect_mx_entry(device: Device) -> gtm.WideipMxPool:
    # An MX record tells where to send the mail for the name.
    view = device.load(gtm.WideipMx, WIDE_IP)
    wide_ip = view.get(gtm.WideipMx, WIDE_IP)
    assert wide_ip is not None and wide_ip.pool_lb_mode == gtm.WideipMxPoolLbMode.RATIO
    entry, = wide_ip.pools.values()
    assert isinstance(entry, gtm.WideipMxPool)
    assert (entry.name, entry.order, entry.ratio) == ("/Common/checkout-mail", 0, 3)
    print(f"MX {wide_ip.name}: pool {entry.name}, order {entry.order}, ratio {entry.ratio}")
    return entry


def inspect_mx_pool(device: Device, pool_name: str) -> None:
    # The member of an MX pool is the name of a mail server.
    view = device.load(gtm.PoolMx, pool_name)
    pool = view.get(gtm.PoolMx, pool_name)
    assert pool is not None and pool.ttl == 60
    member, = pool.members.values()
    assert isinstance(member, gtm.PoolMxMember)
    assert (member.name, member.member_order, member.ratio) == ("/Common/mail.example.test", 0, 2)
    print(f"MX member {member.member_order}: {member.name}, ratio {member.ratio}; TTL {pool.ttl} s")


def inspect_srv_entry(device: Device) -> gtm.WideipSrvPool:
    key = "/Common/_checkout._tcp.example.test"
    # An SRV record gives the host and the port of a service.
    view = device.load(gtm.WideipSrv, key)
    wide_ip = view.get(gtm.WideipSrv, key)
    assert wide_ip is not None and wide_ip.pool_lb_mode == gtm.WideipSrvPoolLbMode.RATIO
    entry, = wide_ip.pools.values()
    assert isinstance(entry, gtm.WideipSrvPool)
    assert (entry.name, entry.order, entry.ratio) == ("/Common/checkout-service", 0, 2)
    print(f"SRV {wide_ip.name}: pool {entry.name}, order {entry.order}, ratio {entry.ratio}")
    return entry


def inspect_srv_pool(device: Device, pool_name: str) -> None:
    # The member of an SRV pool is the name of the host.
    view = device.load(gtm.PoolSrv, pool_name)
    pool = view.get(gtm.PoolSrv, pool_name)
    assert pool is not None and pool.ttl == 30
    member, = pool.members.values()
    assert isinstance(member, gtm.PoolSrvMember)
    assert (member.name, member.member_order, member.ratio) == ("/Common/service.example.test", 0, 5)
    print(f"SRV member {member.member_order}: {member.name}, ratio {member.ratio}; TTL {pool.ttl} s")


def inspect_naptr_entry(device: Device) -> gtm.WideipNaptrPool:
    # A NAPTR record tells a client which service to look for next.
    view = device.load(gtm.WideipNaptr, WIDE_IP)
    wide_ip = view.get(gtm.WideipNaptr, WIDE_IP)
    assert wide_ip is not None and wide_ip.pool_lb_mode == gtm.WideipNaptrPoolLbMode.RATIO
    entry, = wide_ip.pools.values()
    assert isinstance(entry, gtm.WideipNaptrPool)
    assert (entry.name, entry.order, entry.ratio) == ("/Common/checkout-discovery", 0, 1)
    print(f"NAPTR {wide_ip.name}: pool {entry.name}, order {entry.order}, ratio {entry.ratio}")
    return entry


def inspect_naptr_pool(device: Device, pool_name: str) -> None:
    # The member of a NAPTR pool is the next name to look for.
    view = device.load(gtm.PoolNaptr, pool_name)
    pool = view.get(gtm.PoolNaptr, pool_name)
    assert pool is not None and pool.ttl == 90
    member, = pool.members.values()
    assert isinstance(member, gtm.PoolNaptrMember)
    assert (member.name, member.member_order, member.ratio) == ("/Common/discovery.example.test", 0, 4)
    print(f"NAPTR member {member.member_order}: {member.name}, ratio {member.ratio}; TTL {pool.ttl} s")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--record-types", action="store_true", help="compare saved A, AAAA and CNAME entries")
    modes.add_argument("--service-records", action="store_true", help="compare saved MX, SRV and NAPTR entries")
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "dns.scf"
        configuration = CONFIGURATION + RECORD_TYPES if args.record_types else CONFIGURATION
        if args.service_records:
            configuration = SERVICE_RECORDS
        path.write_text(configuration, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.service_records:
                mx_entry = inspect_mx_entry(device)
                inspect_mx_pool(device, mx_entry.name)
                srv_entry = inspect_srv_entry(device)
                inspect_srv_pool(device, srv_entry.name)
                naptr_entry = inspect_naptr_entry(device)
                inspect_naptr_pool(device, naptr_entry.name)
            elif args.record_types:
                ipv6_entry = inspect_ipv6_entry(device)
                inspect_ipv6_pool(device, ipv6_entry.name)
                alias_entry = inspect_alias_entry(device)
                inspect_alias_pool(device, alias_entry.name)
            else:
                entry = inspect_wide_ip(device)
                pool = inspect_dns_pool(device, entry.name)
                inspect_member(pool)
