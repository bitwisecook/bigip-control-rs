# SPDX-License-Identifier: MIT

"""Inspect a declared hostname rule and the two forwarding targets."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/web"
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
                "policyEndpoint": "selectPool",
            },
            "selectPool": {
                "class": "Endpoint_Policy",
                "strategy": "first-match",
                "rules": [
                    {
                        "name": "images",
                        "conditions": [{
                            "type": "httpHost",
                            "event": "request",
                            "host": {"operand": "equals", "values": ["images.example.test"]},
                        }],
                        "actions": [{
                            "type": "forward",
                            "event": "request",
                            "select": {"pool": {"use": "imagesPool"}},
                        }],
                    },
                    {
                        "name": "default",
                        "actions": [{
                            "type": "forward",
                            "event": "request",
                            "select": {"pool": {"bigip": "/Common/fallback"}},
                        }],
                    },
                ],
            },
            "imagesPool": {
                "class": "Pool",
                "members": [{"servicePort": 80, "serverAddresses": ["192.0.2.81"]}],
            },
        },
    },
}


def read_policy(document: Document) -> tuple[as3.EndpointPolicyRule, as3.EndpointPolicyRule]:
    service = document.at(f"{APPLICATION}/service")
    assert isinstance(service, as3.ServiceHttp)
    # Follow the service to its policy. The first rule that matches is the one in use.
    policy = service.policy_endpoint
    assert isinstance(policy, as3.EndpointPolicy)
    assert policy.strategy == as3.EndpointPolicyStrategy.FIRST_MATCH
    assert policy.rules is not None
    images, fallback = policy.rules
    assert isinstance(images, as3.EndpointPolicyRule)
    assert isinstance(fallback, as3.EndpointPolicyRule)
    assert (images.name, fallback.name) == ("images", "default")
    assert not fallback.conditions
    print(f"Policy: {policy.strategy}; ordered rules: {images.name}, {fallback.name}")
    return images, fallback


def read_host_condition(rule: as3.EndpointPolicyRule) -> None:
    (condition,) = rule.conditions
    assert isinstance(condition, as3.PolicyCondition)
    assert condition.type == as3.PolicyConditionType.HTTPHOST
    assert isinstance(condition, as3.PolicyConditionHttpHost)
    assert condition.event == as3.PolicyConditionHttpHostEvent.REQUEST
    # The condition compares the host name of the request.
    compare = condition.host
    assert isinstance(compare, as3.PolicyCompareString)
    assert compare.operand == as3.PolicyCompareStringOperand.EQUALS
    assert compare.values == ("images.example.test",)
    print(f"{rule.name}: {condition.event} host {compare.operand} {compare.values[0]}")


def read_forward_target(rule: as3.EndpointPolicyRule) -> as3.Pool | DeviceLink:
    (action,) = rule.actions
    assert isinstance(action, as3.PolicyAction)
    assert action.type == as3.PolicyActionType.FORWARD
    assert isinstance(action, as3.PolicyActionForward)
    assert action.event == as3.PolicyActionForwardEvent.REQUEST
    # The action sends the request to a pool. That pool can be in the declaration or on the
    # device.
    select = action.select
    assert isinstance(select, as3.PolicyActionForwardSelect)
    target = select.pool
    assert isinstance(target, (as3.Pool, DeviceLink))
    return target


def read_targets(images: as3.EndpointPolicyRule, fallback: as3.EndpointPolicyRule) -> None:
    local = read_forward_target(images)
    existing = read_forward_target(fallback)
    assert isinstance(local, as3.Pool) and local.node.path == f"{APPLICATION}/imagesPool"
    assert isinstance(existing, DeviceLink) and existing.path == "/Common/fallback"
    print(f"Declared pool: {local.node.path}; existing pool: {existing.path}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    images, fallback = read_policy(document)
    read_host_condition(images)
    read_targets(images, fallback)
