# SPDX-License-Identifier: MIT

"""Prepare REST and tmsh inputs and inspect a versioned operation result locally."""

from bigip_control import invoke
from bigip_control.driver.rest import QueryValue, request_target
from bigip_control.driver.tmsh import Argument, Command, Verb


def encode_options() -> None:
    # Give the options of iControl REST as Python values. The function writes them in the form of
    # a URL.
    options: dict[str, QueryValue] = {"expandSubcollections": True, "$top": 2, "$select": "name,kind"}
    target = request_target("/mgmt/tm/ltm/pool", query=options)
    assert target == "/mgmt/tm/ltm/pool?%24select=name%2Ckind&%24top=2&expandSubcollections=true"
    print(f"REST target: {target}")


def prepare_tmsh() -> None:
    # A list becomes a pair of braces in tmsh. The library adds the quotation marks that tmsh
    # needs.
    arguments: list[Argument] = ["members", "modify", ["/P/node:80", ["ratio", "4"]]]
    command = Command(Verb.MODIFY, "ltm pool", "/P/checkout", arguments=arguments)
    assert command.arguments == ("members", "modify", ("/P/node:80", ("ratio", "4")))
    print("tmsh command: nested member and ratio arguments prepared")


def inspect_envelope() -> None:
    # Each result has a version, and a result or an error.
    valid = invoke("monitor_policy", "/Common/tcp")
    assert valid["version"] == 1 and "error" not in valid
    result = valid["result"]
    assert isinstance(result, dict) and result["mode"] == "all_of"
    print(f"Version {valid['version']} result: {result['mode']}")

    # This monitor rule is not complete, so the answer has an error.
    invalid = invoke("monitor_policy", "min 2 of { /Common/tcp }")
    assert invalid["version"] == 1 and "result" not in invalid
    error = invalid["error"]
    assert isinstance(error, dict) and error["code"] == "bigip.protocol.invalid-request"
    print(f"Version {invalid['version']} error: {error['code']}")


if __name__ == "__main__":
    encode_options()
    prepare_tmsh()
    inspect_envelope()
