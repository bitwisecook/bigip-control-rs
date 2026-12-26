# SPDX-License-Identifier: MIT

"""Rehearse a checked stage on two LTM fixtures with a GTM publication step."""

from bigip_control import Adaptor, Cohort, Connection, Estate, RestDriver, ServingPath, Stage, pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"
WIDE_IP = "/P/shop.example"
PEERS = ("east-a", "east-b")
BLUE, GREEN = "/P/shop_blue", "/P/shop_green"


def main():
    ltm = {name: FixtureDevice.with_pool(POOL, [(MEMBER, 2)]) for name in PEERS}
    for target in ltm.values():
        target.serve("/P/vs_blue", "/Common/tcp")
        target.serve("/P/vs_green", "/Common/tcp")

    dns = FixtureDevice.with_pool("/P/sentinel", [])
    dns.add_wide_ip(WIDE_IP, [(BLUE, True), (GREEN, False)])
    connections = {
        name: RestDriver(Connection.exchange(target))
        for name, target in {**ltm, "dns": dns}.items()
    }
    path = ServingPath("shop", "dns", WIDE_IP, (
        Cohort(BLUE, [(name, "/P/vs_blue") for name in PEERS]),
        Cohort(GREEN, [(name, "/P/vs_green") for name in PEERS]),
    ))

    with Adaptor.open(connections) as adaptor:
        estate = Estate(adaptor, serving=[path])
        stage = estate.transaction("checkout", Stage("promote-green", list(PEERS)))
        stage.edit_each(lambda _, draft: draft.set(pool(POOL), ["members", MEMBER, "ratio"], 6))
        plan = stage.cohorts()[0]
        assert (plan.live.pool, plan.idle.pool) == (BLUE, GREEN)
        assert all(not item.blockers for item in stage.preview().values())
        prepared = stage.prepare()
        assert dns.gtm_pool_enabled(BLUE) and not dns.gtm_pool_enabled(GREEN)
        print("Prepared LTM stage; GTM still selects blue")

        results = prepared.commit()
        assert list(results) == [*PEERS, "traffic:shop"]
        assert all(result.committed for result in results.values())
        assert [peer.ratio(POOL, MEMBER) for peer in ltm.values()] == [6, 6]
        assert dns.gtm_pool_enabled(GREEN) and not dns.gtm_pool_enabled(BLUE)
        print("Committed LTM stage; GTM selects green")

        for authority in ("traffic:shop", *reversed(PEERS)):
            assert results[authority].revert().committed
        assert dns.gtm_pool_enabled(BLUE) and not dns.gtm_pool_enabled(GREEN)
        assert [peer.ratio(POOL, MEMBER) for peer in ltm.values()] == [2, 2]
        print("Restored blue publication and both starting member ratios")


if __name__ == "__main__":
    main()
