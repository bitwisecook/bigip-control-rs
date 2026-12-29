# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Fail one exchange of the program in each way, for bindings/tests/test_error_matrix.py."""

import sys

from bigip_control import Adaptor, BigipError, Connection, InDoubtError, RestDriver, pool
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
FAULTS = {
    "rest-transaction": ("PATCH", "/mgmt/tm/transaction/"),
    "rest-read": ("GET", "/mgmt/tm/ltm/pool"),
}


class Faulty(Exchange):
    def __init__(self, device: FixtureDevice, route: str, apply: bool, status: int, body: str) -> None:
        self.device, self.apply, self.status, self.body = device, apply, status, body
        self.method, self.path = FAULTS[route]
        self.sends = 0

    def send(self, request: Request) -> Response:
        if request.method != self.method or self.path not in request.target:
            return self.device.send(request)
        self.sends += 1
        if self.apply:
            self.device.send(request)
        if not self.status:
            raise ConnectionResetError("no reply")
        return Response(self.status, (("Content-Type", "application/json"),), self.body.encode())


def shown(error: BigipError) -> str:
    kind = "in-doubt" if isinstance(error, InDoubtError) else "error"
    retryable = str(error.retryable()).lower()
    return ",".join((kind, error.class_, error.code, error.delivery, error.retry, retryable))


def write(adaptor: Adaptor, device: FixtureDevice, exchange: Faulty) -> dict[str, object]:
    tx = adaptor.device("east-a").transaction()
    tx.edit(pool(POOL)).members[WEB1].ratio = 5
    out: dict[str, object] = {}
    try:
        out["result"] = "committed" if tx.commit().committed else "unchanged"
    except BigipError as error:
        out["result"] = shown(error)
    out["applied"] = str(device.ratio(POOL, WEB1) == 5).lower()
    assert tx.run is not None
    out["state"] = tx.run.status().state
    if out["state"] == "in-doubt":
        adaptor.recover()
        run = adaptor.run(tx.run.id)
        try:
            out["recovered"] = "committed" if run.outcome().committed else "unchanged"
        except BigipError as error:
            out["recovered"] = shown(error)
        out["recovered_state"] = run.status().state
    return out | {"sends": exchange.sends}


def read(adaptor: Adaptor, exchange: Faulty) -> dict[str, object]:
    device = adaptor.device("east-a")
    try:
        view = device.load(keys=[pool(POOL)])
        result = view.observation(pool(POOL)).presence
    except BigipError as error:
        result = shown(error)
    return {"result": result, "sends": exchange.sends}


def main() -> None:
    for line in sys.stdin:
        case, action, status, body = line.rstrip("\n").split("\t")
        device = FixtureDevice.with_pool(POOL, [(WEB1, 2)])
        route = case.split("/")[0]
        exchange = Faulty(device, route, action == "apply", int(status), body)
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(exchange))})
        fields = write(adaptor, device, exchange) if route == "rest-transaction" else read(adaptor, exchange)
        print(case, *(f"{name}={value}" for name, value in fields.items()), sep="\t", flush=True)


if __name__ == "__main__":
    main()
