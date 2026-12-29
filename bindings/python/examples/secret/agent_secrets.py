# SPDX-License-Identifier: MIT

"""Check that an agent can supply the secrets of a plan.

The program shows the size of each secret, and never the secret. It does not connect to
a device.

    python agent_secrets.py agent.toml manifest.json
    python agent_secrets.py --fixture
    python agent_secrets.py --requirements checkout-rehearsal.json
"""

from pathlib import Path
import json
import sys

from bigip_control import estate
from bigip_control.errors import InvalidError
from bigip_control.secret import (
    Found, SecretAgent, SecretError, SecretLookup, SecretMap, SecretReason,
    SecretResolver, SecretSource, SecretToken, SecretValue, resolve,
)


def mounted_file(lookup):
    """Read a secret that another program, such as Vault Agent, writes to a file."""
    # The map gives the directory, and the token gives the name of the file.
    # None tells the agent that there is no such secret.
    path = Path(lookup.settings["directory"], lookup.location)
    return path.read_bytes().removesuffix(b"\n") if path.is_file() else None


FIXTURE_MAP = """
[sources.local-fixture]
kind = "memory"
allow = [{ application = "checkout", locations = ["shop/probe"] }]

[secrets.checkout-probe]
source = "local-fixture"
secret = "shop/probe"
version = "3"
"""


class FixtureResolver(SecretResolver):
    def __init__(self):
        self.lookups: list[SecretLookup] = []

    def resolve(self, lookup: SecretLookup) -> Found:
        self.lookups.append(lookup)
        if (lookup.location, lookup.version) == ("shop/probe", "3"):
            return SecretValue(b"synthetic-value")
        return None


def inspect_map(secret_map: SecretMap) -> SecretToken:
    token = SecretToken("checkout-probe")
    lookup = secret_map.lookup("checkout", token)
    assert lookup.application == "checkout" and lookup.kind == "memory"
    assert (lookup.location, lookup.version) == ("shop/probe", "3")
    assert token.to_wire() == {"secret": "checkout-probe"}
    return token


def resolve_fixture(agent: SecretAgent, token: SecretToken) -> None:
    resolver: SecretSource = agent.for_application("checkout")
    value: SecretValue
    with resolve(resolver, token) as value:
        assert len(value) > 0
        assert repr(value) == "SecretValue(hidden)"
    assert len(value) == 0
    print("Fixture resolved, value hidden and cleared")


def inspect_refusal(agent: SecretAgent, token: SecretToken) -> None:
    try:
        agent.check("other", token)
    except SecretError as error:
        assert error.reason is SecretReason.NOT_ALLOWED
        print(f"Refused: {error.reason.value}")
    else:
        raise AssertionError("This application has no matching grant")


def run_fixture():
    secret_map = SecretMap.loads(FIXTURE_MAP)
    token = inspect_map(secret_map)
    resolver = FixtureResolver()
    agent = SecretAgent(secret_map, {"memory": resolver})
    resolve_fixture(agent, token)
    inspect_refusal(agent, token)
    assert len(resolver.lookups) == 1


def inspect_requirements(manifest):
    token = SecretToken("checkout-probe")
    monitor_id = {"authority": "east", "kind": "ltm/monitor/http", "name": "/Common/checkout-probe"}
    monitor_desired = {"interval": 5, "timeout": 16, "password": token}
    monitor = {"id": monitor_id, "desired": monitor_desired, "requires": []}
    pool = next(item for item in manifest["objects"] if item["id"]["kind"] == "ltm/pool")
    pool["requires"].append(monitor_id)
    pool["desired"]["monitor_policy"] = {"mode": "all_of", "monitors": [monitor_id["name"]]}
    manifest["objects"].append(monitor)

    resolver = FixtureResolver()
    agent = SecretAgent(SecretMap.loads(FIXTURE_MAP), {"memory": resolver})
    required = estate.secrets(manifest)
    assert required == {"east": (token,)} and not resolver.lookups
    print(f"Requirements: east {required['east'][0].to_wire()['secret']}; {len(resolver.lookups)} resolver calls")
    agent.check(manifest["application"], required["east"][0])
    assert len(resolver.lookups) == 1
    print("Agent validation: 1 synthetic read")

    monitor_desired["password"] = SecretToken("shop/probe#password")
    try:
        estate.secrets(manifest)
    except InvalidError as error:
        assert "add a source to give a location" in str(error)
        print("Refused: a located token needs a source")
    else:
        raise AssertionError("Expected a source-less located token to be refused")


def read_files(map_path, manifest_path):
    # The map tells which application can read which secret, and from which source.
    agent = SecretAgent(SecretMap.loads(map_path.read_text()), {"file": mounted_file})
    manifest = json.loads(manifest_path.read_text())

    # The manifest has only tokens. Ask the agent for the secret of each token.
    for authority, tokens in estate.secrets(manifest).items():
        for token in tokens:
            try:
                # The library clears the memory of the secret at the end of this block.
                with agent.get(manifest["application"], token) as value:
                    print(authority, token, len(value), "bytes")
            # Show why the agent refused, for example because the application has no permission.
            except SecretError as error:
                print(authority, token, error.reason.value)


if __name__ == "__main__":
    if sys.argv[1:] == ["--fixture"]:
        run_fixture()
    elif sys.argv[1:2] == ["--requirements"]:
        fixture, = sys.argv[2:]
        manifest = json.loads(Path(fixture).read_text(encoding="utf-8"))["manifest"]
        inspect_requirements(manifest)
    else:
        read_files(*map(Path, sys.argv[1:]))
