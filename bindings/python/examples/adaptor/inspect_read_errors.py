# SPDX-License-Identifier: MIT

"""Distinguish local errors from answered device refusals using fixtures."""

import json
from collections.abc import Callable

from bigip_control import Adaptor, Connection, RestDriver, pool
from bigip_control.driver.rest import Response
from bigip_control.errors import (
    BigipError, DeniedError, MissingInputError, Native, NotFoundError, UnauthenticatedError,
    UnavailableError,
)
from bigip_control.secret import SecretToken, resolve
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"


# This carrier answers each request with one HTTP status.
class Answer(Exchange):
    verifies_tls = True

    def __init__(self, status: int) -> None:
        self.status = status

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        return Response(self.status, (), json.dumps({"code": self.status, "message": "simulated response"}).encode())


def inspect_answer(status: int, expected: type[BigipError]) -> None:
    drivers = {"east": RestDriver(Connection.exchange(Answer(status)))}
    with Adaptor.open(drivers) as adaptor:
        try:
            # A refusal has the class of its cause, and the HTTP status is in `native`. Another
            # try gives the same answer, so the library does not repeat it.
            adaptor.device("east").load(keys=[pool(POOL)])
        except (DeniedError, UnauthenticatedError) as error:
            evidence: Native = error.native
            assert isinstance(error, expected) and isinstance(error, PermissionError)
            assert evidence.status == status and error.delivery == "answered"
            assert error.code == f"bigip.rest.{status}" and not error.retryable()
            print(f"HTTP {evidence.status}: {type(error).__name__}; {error.code}; {error.delivery}")
        else:
            raise AssertionError("Expected the fixture response to refuse the read")


def inspect_absence() -> None:
    # An object that does not exist is not an error of the read.
    fixture = FixtureDevice.with_pool(POOL, [("/P/node:80", 1)])
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    with Adaptor.open(drivers) as adaptor:
        key = pool("/P/retired")
        view = adaptor.device("east").load(keys=[key])
        # `get` gives `None`, and the square brackets give an error. Neither of them sends a
        # request.
        assert view.get(key) is None
        requests = len(fixture.log)
        try:
            view[key]
        except NotFoundError as error:
            assert error.code == "bigip.view.not-found" and error.delivery == "not-sent"
            assert len(fixture.log) == requests
            print(f"Absent object: {error.code}; local access")
        else:
            raise AssertionError("Expected strict access to refuse the absent pool")


def inspect_lookup(resolver: Callable[[object], None]) -> None:
    try:
        # The program asks its own function for a secret. The function can have no such secret, or
        # it can fail.
        resolve(resolver, SecretToken("fixture-only"))
    except (MissingInputError, UnavailableError) as error:
        assert error.delivery == "not-sent" and not error.retryable()
        if isinstance(error, MissingInputError):
            assert error.code == "bigip.secret.not-found" and isinstance(error, LookupError)
            print(f"Missing input: {error.code}; {error.delivery}")
        else:
            assert error.code == "bigip.secret.resolver-failed" and isinstance(error, ConnectionError)
            print(f"Unavailable resolver: {error.code}; {error.delivery}")
    else:
        raise AssertionError("Expected resolution to fail for the synthetic token")


# This function does not know the secret.
def missing(_lookup: object) -> None:
    return None


# This function cannot connect to the store of the secrets.
def disconnected(_lookup: object) -> None:
    raise ConnectionRefusedError("simulated resolver failure")


if __name__ == "__main__":
    inspect_answer(401, UnauthenticatedError)
    inspect_answer(403, DeniedError)
    inspect_absence()
    inspect_lookup(missing)
    inspect_lookup(disconnected)
