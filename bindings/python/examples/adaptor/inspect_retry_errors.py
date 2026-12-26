# SPDX-License-Identifier: MIT

"""Read the attempt history and retry advice of synthetic REST failures."""

from bigip_control import Adaptor, Connection, RestDriver, pool
from bigip_control.driver.rest import Response
from bigip_control.errors import ExhaustedError, Try, UnavailableError
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"


class RateLimited(Exchange):
    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        return Response(429, (("Retry-After", "31"),), b'{"message":"simulated rate limit"}')


def inspect_limit() -> None:
    drivers = {"east": RestDriver(Connection.exchange(RateLimited()))}
    with Adaptor.open(drivers) as adaptor:
        try:
            adaptor.device("east").load(keys=[pool(POOL)])
        except ExhaustedError as error:
            assert error.code == "bigip.rest.429" and error.delivery == "answered"
            assert error.retry == "after-delay" and error.retry_after is not None
            assert error.native.status == 429
            print(f"Rate limit: {error.code}; {error.retry}; {error.delivery}")
        else:
            raise AssertionError("Expected the fixture rate limit to stop the read")


def inspect_tries() -> None:
    fixture = FixtureDevice.with_pool(POOL, [("/P/node:80", 1)])
    for _ in range(3):
        fixture.fault("GET", "/mgmt/tm/ltm/pool", False)
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    with Adaptor.open(drivers) as adaptor:
        try:
            adaptor.device("east").load(keys=[pool(POOL)])
        except UnavailableError as error:
            tries: tuple[Try, ...] = error.attempts
            assert len(tries) == 3
            assert all(attempt.delivery == "not-sent" and attempt.class_ == "unavailable" for attempt in tries)
            assert [attempt.at for attempt in tries] == sorted(attempt.at for attempt in tries)
            print(f"Failed read: {len(tries)} tries; last {tries[-1].code}; {tries[-1].delivery}")
        else:
            raise AssertionError("Expected the read to exhaust its fixture attempts")


if __name__ == "__main__":
    inspect_limit()
    inspect_tries()
