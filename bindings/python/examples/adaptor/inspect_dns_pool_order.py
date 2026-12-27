# SPDX-License-Identifier: MIT

"""Inspect saved Wide IP pool and member placement in a local SCF."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import gtm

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

WIDE_IP = "/Common/checkout.example.test"
POOL = "/Common/checkout-dns"


def inspect_wide_ip(device: Device) -> gtm.WideipAPool:
    view = device.load(gtm.WideipA, WIDE_IP)
    wide_ip = view.get(gtm.WideipA, WIDE_IP)
    assert wide_ip is not None and wide_ip.pool_lb_mode == gtm.WideipAPoolLbMode.RATIO
    entry = wide_ip.pools[POOL]
    assert isinstance(entry, gtm.WideipAPool)
    assert entry.order == 0 and entry.ratio == 3
    print(f"Wide IP A pool entry: {entry.name}, order {entry.order}, ratio {entry.ratio}")
    return entry


def inspect_dns_pool(device: Device, pool_name: str) -> gtm.PoolA:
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
    ordered = sorted(entries)
    assert ordered == [(0, "/Common/edge:checkout", 2), (1, "/Common/edge:backup", 5)]
    for member_order, name, ratio in ordered:
        print(f"Member {member_order}: {name}, ratio {ratio}")


def inspect_ipv6_entry(device: Device) -> gtm.WideipAaaaPool:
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--record-types", action="store_true", help="compare saved A, AAAA and CNAME entries")
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "dns.scf"
        configuration = CONFIGURATION + RECORD_TYPES if args.record_types else CONFIGURATION
        path.write_text(configuration, encoding="utf-8")
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.record_types:
                ipv6_entry = inspect_ipv6_entry(device)
                inspect_ipv6_pool(device, ipv6_entry.name)
                alias_entry = inspect_alias_entry(device)
                inspect_alias_pool(device, alias_entry.name)
            else:
                entry = inspect_wide_ip(device)
                pool = inspect_dns_pool(device, entry.name)
                inspect_member(pool)
