# SPDX-License-Identifier: MIT

"""Inspect a transport exchange with an in-memory iControl REST device."""

from bigip_control import Connection, RestDriver
from bigip_control.driver.rest import Response as RestResponse, Route, request_target
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
POOL_ROUTE = "/mgmt/tm/ltm/pool/{resource-id}"


class FixtureExchange(Exchange):
    def __init__(self, device: FixtureDevice):
        self.device = device

    def send(self, request: Request) -> Response:
        return self.device.send(request)


def main():
    device = FixtureDevice.with_pool(POOL, [("/P/web1:8443", 2)])
    exchange = FixtureExchange(device)
    target = request_target(POOL_ROUTE, POOL)
    request = Request("GET", target, (), b"")
    response = exchange.send(request)
    assert isinstance(response, RestResponse)
    assert response.status == 200
    payload = response.json()
    assert payload["name"] == "checkout"
    driver = RestDriver(Connection.exchange(exchange))
    route = Route(driver, POOL_ROUTE)
    assert route.get(POOL).json() == payload
    assert device.commits == 0
    print(f"{request.method} {response.status} {payload['name']}")


if __name__ == "__main__":
    main()
