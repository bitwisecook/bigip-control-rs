# SPDX-License-Identifier: MIT

"""Inspect declared HTTP path, redirect and response header actions."""

from bigip_control.document import Document, as3

APPLICATION = "/edge/web"


# Make a rule with one condition on the path and one action.
def path_rule(name: str, prefix: str, action: dict[str, object]) -> dict[str, object]:
    return {
        "name": name,
        "conditions": [{
            "type": "httpUri",
            "event": "request",
            "path": {"operand": "starts-with", "values": [prefix]},
        }],
        "actions": [action],
    }


DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "service": {
                "class": "Service_HTTP",
                "virtualAddresses": ["192.0.2.80"],
                "policyEndpoint": "help",
            },
            "help": {
                "class": "Endpoint_Policy",
                "strategy": "first-match",
                "rules": [
                    path_rule("old-help", "/old-help/", {
                        "type": "httpRedirect", "event": "request",
                        "code": 308, "location": "https://help.example.test/help/",
                    }),
                    path_rule("documentation", "/help/", {
                        "type": "httpHeader", "event": "response",
                        "insert": {"name": "X-Documentation", "value": "current"},
                    }),
                    path_rule("archive", "/archive/", {
                        "type": "httpHeader", "event": "response",
                        "replace": {"name": "X-Documentation", "value": "archive"},
                    }),
                    path_rule("export", "/export/", {
                        "type": "httpHeader", "event": "response",
                        "remove": {"name": "X-Documentation"},
                    }),
                ],
            },
        },
    },
}


def read_policy(document: Document) -> dict[str, as3.EndpointPolicyRule]:
    service = document.at(f"{APPLICATION}/service")
    assert isinstance(service, as3.ServiceHttp)
    # Follow the service to its policy. Then find each rule by its name.
    policy = service.policy_endpoint
    assert isinstance(policy, as3.EndpointPolicy) and policy.rules is not None
    return {rule.name: rule for rule in policy.rules}


def read_path_match(rule: as3.EndpointPolicyRule) -> None:
    # The condition looks at the start of the path in the request.
    (condition,) = rule.conditions
    assert isinstance(condition, as3.PolicyConditionHttpUri)
    assert condition.event == as3.PolicyConditionHttpUriEvent.REQUEST
    compare = condition.path
    assert isinstance(compare, as3.PolicyCompareString)
    assert compare.operand == as3.PolicyCompareStringOperand.STARTS_WITH
    assert compare.values == ("/old-help/",)
    print(f"Path match at {condition.event}: {compare.operand} {compare.values[0]}")


def read_redirect(rule: as3.EndpointPolicyRule) -> None:
    # This action sends the client to another address, and the request does not go to a pool.
    (redirect,) = rule.actions
    assert isinstance(redirect, as3.PolicyActionHttpRedirect)
    assert redirect.event == as3.PolicyActionHttpRedirectEvent.REQUEST
    assert redirect.code == 308 and redirect.location == "https://help.example.test/help/"
    print(f"Redirect at {redirect.event}: {redirect.code} to {redirect.location}")


def read_header_action(rule: as3.EndpointPolicyRule) -> as3.PolicyActionHttpHeader:
    (action,) = rule.actions
    assert isinstance(action, as3.PolicyActionHttpHeader)
    assert action.event == as3.PolicyActionHttpHeaderEvent.RESPONSE
    return action


def read_insert(rule: as3.EndpointPolicyRule) -> None:
    action = read_header_action(rule)
    # An insert adds a header. The header can then be there two times.
    insert = action.insert
    assert isinstance(insert, as3.PolicyActionHttpHeaderInsert)
    assert (insert.name, insert.value) == ("X-Documentation", "current")
    print(f"Header insert at {action.event}: {insert.name} = {insert.value}")


def read_replace(rule: as3.EndpointPolicyRule) -> None:
    action = read_header_action(rule)
    # A replace gives the header a new value.
    replace = action.replace
    assert isinstance(replace, as3.PolicyActionHttpHeaderReplace)
    assert (replace.name, replace.value) == ("X-Documentation", "archive")
    print(f"Header replace at {action.event}: {replace.name} = {replace.value}")


def read_remove(rule: as3.EndpointPolicyRule) -> None:
    action = read_header_action(rule)
    # A remove needs only the name.
    remove = action.remove
    assert isinstance(remove, as3.PolicyActionHttpHeaderRemove)
    assert remove.name == "X-Documentation"
    print(f"Header remove at {action.event}: {remove.name}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    rules = read_policy(document)
    read_path_match(rules["old-help"])
    read_redirect(rules["old-help"])
    read_insert(rules["documentation"])
    read_replace(rules["archive"])
    read_remove(rules["export"])
