# SPDX-License-Identifier: MIT

"""Inspect a transport exchange with an in-memory iControl REST device."""

from bigip_control import Connection, RestDriver
from bigip_control.driver.rest import Response as RestResponse, Route, request_target
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
POOL_ROUTE = "/mgmt/tm/ltm/pool/{resource-id}"


# An exchange takes one request and gives one response. The driver uses it in place of a network
# connection.
class FixtureExchange(Exchange):
    def __init__(self, device: FixtureDevice):
        self.device = device

    def send(self, request: Request) -> Response:
        return self.device.send(request)


def main():
    # Make a pool with one member. The device is only in memory.
    device = FixtureDevice.with_pool(POOL, [("/P/web1:8443", 2)])
    exchange = FixtureExchange(device)
    # Put the name of the pool in the route. The function writes `/P/checkout` as `~P~checkout`.
    target = request_target(POOL_ROUTE, POOL)
    request = Request("GET", target, (), b"")
    # Send the request yourself, and read the JSON of the response.
    response = exchange.send(request)
    assert isinstance(response, RestResponse)
    assert response.status == 200
    payload = response.json()
    assert payload["name"] == "checkout"
    # Send the same request through the REST driver. The result is the same.
    driver = RestDriver(Connection.exchange(exchange))
    route = Route(driver, POOL_ROUTE)
    assert route.get(POOL).json() == payload
    # The program read the pool two times and changed nothing.
    assert device.commits == 0
    print(f"{request.method} {response.status} {payload['name']}")


if __name__ == "__main__":
    main()
