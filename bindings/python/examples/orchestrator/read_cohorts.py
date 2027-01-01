# SPDX-License-Identifier: MIT

"""Find the serving and idle cohorts of an estate before planning changes."""

from bigip_control import Adaptor, Cohort, Connection, Estate, RestDriver, ServingPath, Stage, TrafficPlan
from bigip_control.errors import InvalidError
from bigip_control.transport.fixture import FixtureDevice

DNS_NAME = "/P/shop.example"
PEERS = ["east", "west"]


def serving_path():
    # A cohort is a pool in DNS, with its virtual servers on each device.
    blue = Cohort("/P/blue", [(name, "/P/listener-blue") for name in PEERS])
    green = Cohort("/P/green", [(name, "/P/listener-green") for name in PEERS])
    return ServingPath("shop", "dns", DNS_NAME, (blue, green))


def fixtures(green_enabled=False):
    # Make a DNS device and two traffic devices. The Wide IP uses the blue pool.
    dns = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
    dns.add_wide_ip(DNS_NAME, [("/P/blue", True), ("/P/green", green_enabled)])
    devices = {
        name: FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
        for name in PEERS
    }
    devices["dns"] = dns
    return dns, {name: RestDriver(Connection.exchange(device)) for name, device in devices.items()}


def plan_idle_change():
    dns, drivers = fixtures()
    with Adaptor.open(drivers) as adaptor:
        estate = Estate(adaptor, serving=[serving_path()])
        transaction = estate.transaction("checkout", Stage("all", PEERS))
        assert not dns.log and transaction.guarantee == "atomic-for-traffic"
        # The library reads the DNS device and finds which cohort serves the traffic.
        found = transaction.cohorts()
        assert len(found) == 1
        # A change goes to the idle cohort, so the traffic does not see it before the switch.
        plan: TrafficPlan = found[0]
        assert plan.path == "shop" and plan.dns == "dns"
        assert plan.live.pool == "/P/blue" and plan.idle.pool == "/P/green"
        assert plan.idle.listeners == [(name, "/P/listener-green") for name in PEERS]
        print(f"{plan.path}: live {plan.live.pool}, idle {plan.idle.pool}")
    assert dns.log and all(method == "GET" for method, _ in dns.log)
    assert dns.commits == 0


def refuse_multiple_enabled():
    dns, drivers = fixtures(green_enabled=True)
    with Adaptor.open(drivers) as adaptor:
        estate = Estate(adaptor, serving=[serving_path()])
        transaction = estate.transaction("checkout", Stage("all", PEERS))
        try:
            # The two cohorts are enabled here. The library cannot know which one is idle, so it
            # refuses.
            transaction.cohorts()
        except InvalidError as error:
            assert error.code == "bigip.estate.cohorts"
            print(f"Refused: {error.code}")
        else:
            raise AssertionError("This path has two enabled cohorts")
    assert dns.log and all(method == "GET" for method, _ in dns.log)
    assert dns.commits == 0


if __name__ == "__main__":
    plan_idle_change()
    refuse_multiple_enabled()
