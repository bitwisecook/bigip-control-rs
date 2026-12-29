# SPDX-License-Identifier: MIT

"""Select an auxiliary statistics driver and attach a Configuration utility driver locally."""

import json

from bigip_control import Adaptor, Connection, RestDriver, TmctlDriver, TmuiDriver
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

NAME = "/Common/service"
KIND = "ltm/virtual"
ROLE = "/mgmt/tm/auth/user/stat-reader"
SHELL = "/mgmt/tm/util/bash"
REST_CONFIG = "/mgmt/tm/ltm/virtual/~Common~service?expandSubcollections=true"
REST_STATS = "/mgmt/tm/ltm/virtual/stats"


class RestFixture(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.calls: list[str] = []

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        self.calls.append(request.target)
        if request.target == REST_CONFIG:
            value = {"fullPath": NAME, "generation": 7, "description": "configuration"}
        else:
            assert request.target == REST_STATS
            entries = {"tmName": {"description": NAME}, "clientside.bitsIn": {"value": 80}}
            value = {"entries": {"service": {"nestedStats": {"entries": entries}}}}
        return Response(200, (), json.dumps(value).encode())


class ShellFixture(Exchange):
    verifies_tls = True

    def __init__(self, role: str, partition: str) -> None:
        self.role = role
        self.partition = partition
        self.calls: list[str] = []

    def send(self, request: Request) -> Response:
        self.calls.append(request.target)
        if request.target == ROLE:
            assert request.method == "GET"
            value = {"partitionAccess": [{"name": self.partition, "role": self.role}]}
        else:
            assert (request.method, request.target) == ("POST", SHELL)
            command = json.loads(request.content)
            assert command["command"] == "run" and "( tmctl -c virtual_server_stat )" in command["utilCmdArgs"]
            value = {"kind": "tm:util:bash:runstate",
                     "commandResult": f"name,clientside.bytes_in\n{NAME},11\n\n__bigip_shell_status=0\n"}
        return Response(200, (), json.dumps(value).encode())


def check_statistics_driver(role: str, partition: str, expected_source: str, expected_bytes: int) -> None:
    rest = RestFixture()
    shell = ShellFixture(role, partition)
    rest_driver = RestDriver(Connection.exchange(rest))
    shell_login = Connection.exchange(shell).with_account("stat-reader")
    tmctl = TmctlDriver(Connection.shell_over_rest(shell_login))
    with Adaptor.open({"east": [tmctl, rest_driver]}) as adaptor:
        device = adaptor.device("east")
        key = device.key(KIND, NAME)
        view = device.load(keys=[key])
        assert rest.calls and not shell.calls
        sample, = device.statistics(view, KIND).samples(key)
        count = sample.values[f"{KIND}#clientside.bytes-in"]
        assert (sample.source, count) == (expected_source, expected_bytes)
        assert shell.calls == ([ROLE, SHELL] if expected_source == "tmctl" else [ROLE])
        assert (REST_STATS in rest.calls) == (expected_source == "rest")
        print(f"Statistics for {partition}/{role}: {sample.source}, {count} bytes")


def attach_tmui() -> None:
    fixture = FixtureDevice.with_pool("/P/checkout", [("/P/node:80", 1)]).verified()
    connection = Connection.exchange(fixture).with_account("fixture-admin")
    utility = TmuiDriver(connection)
    assert utility.connection.account == "fixture-admin"
    with Adaptor.open({"east": RestDriver(connection, tmui=utility)}) as adaptor:
        assert adaptor.device("east").authority == "east"
    assert fixture.log == []
    print("TMUI: attached without a device request")


if __name__ == "__main__":
    check_statistics_driver("admin", "all-partitions", "tmctl", 11)
    check_statistics_driver("manager", "Common", "rest", 10)
    attach_tmui()
