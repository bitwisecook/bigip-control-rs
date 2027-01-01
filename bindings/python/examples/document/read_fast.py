# SPDX-License-Identifier: MIT

"""Inspect parameters for a known and a custom FAST template."""

from collections.abc import Mapping

from bigip_control.document import fast

BUILT_IN = {
    "name": "bigip-fast-templates/http",
    "parameters": {
        "tenant_name": "shop",
        "application_name": "web",
        "virtual_address": "192.0.2.1",
        "pool_members": [{"serverAddresses": ["198.51.100.1"]}],
    },
}


def read_http():
    # The library knows the templates of F5. Their parameters have a class with types.
    definition = fast.parse(BUILT_IN).root
    assert isinstance(definition, fast.FastApplicationDefinitionBigipFastTemplatesHttp)
    parameters = definition.parameters
    assert isinstance(parameters, fast.HttpParameters) and parameters.pool_members
    member: fast.HttpParametersPoolMembers = parameters.pool_members[0]
    assert member.server_addresses
    assert str(member.server_addresses[0]) == "198.51.100.1"
    print(f"Built-in HTTP member {member.server_addresses[0]}")


def read_custom():
    # The library does not know this template, so the parameters are a dictionary.
    definition = fast.parse({"name": "example/custom", "parameters": {"size": 5}}).root
    assert isinstance(definition, fast.FastApplicationDefinition)
    assert isinstance(definition.parameters, Mapping)
    assert definition.parameters["size"] == 5
    print(f"Custom parameter size {definition.parameters['size']}")


if __name__ == "__main__":
    read_http()
    read_custom()
