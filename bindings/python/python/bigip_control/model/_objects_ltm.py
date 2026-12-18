# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""LTM objects: virtual servers, pools, pool members, nodes and iRules."""

from __future__ import annotations

from bigip_control.model import addresses
from bigip_control.model.objects import (
    BigipObject,
    Draft,
    Link,
    LinkList,
    Links,
    LinkState,
    Objects,
    Parts,
    Value,
    _edit,
    _Source,
    address,
    destination,
    flag,
    number,
    text,
)


class Node(BigipObject, kind="ltm node"):
    """A server. The name of a pool member starts with the name of its node."""

    __slots__ = ()

    address: Value[addresses.Address] = Value(address, required=True)
    """Set only when the node is created."""
    description: Value[str | None] = Value(text)
    ratio: Value[int] = Value(number)


class PoolMemberLinks(Links):
    """The links of a pool member, as the configuration has them."""

    __slots__ = ()

    @property
    def node(self) -> LinkState[Node]:
        return self._one(PoolMember.node)


class PoolMember(BigipObject, kind="ltm pool members"):
    """A node and a port in a pool."""

    __slots__ = ()

    node: Link[Node] = Link()
    """It cannot be changed, because it gives the member its name."""
    destination: Value[addresses.Destination] = Value(destination, required=True, fixed=True)
    """Where it receives traffic: its address, and the port in its name."""
    description: Value[str | None] = Value(text)
    ratio: Value[int] = Value(number)
    priority_group: Value[int] = Value(number)

    @property
    def links(self) -> PoolMemberLinks:
        """The links as configured. A read of them never fails."""
        return PoolMemberLinks(self)


class PoolMembers(Parts[PoolMember]):
    """The members of one pool. The keys are full names."""

    def add(self, node: Node, port: int, **fields: object) -> PoolMember:
        """Add a member. The pool must be open in a draft."""
        source = self._owner._source
        if not isinstance(source, Draft):
            _edit(self._owner, "add_part")
            raise AssertionError("a view refuses every edit")
        return source._add(
            PoolMember,
            fields,
            "add_part",
            owner=self._owner._at,
            kind=PoolMember._kind,
            named_after=source._own(node),
            port=int(addresses.Port(port)),
        )


class PoolLinks(Links):
    """The links of a pool, as the configuration has them."""

    __slots__ = ()

    @property
    def monitors(self) -> tuple[LinkState[BigipObject], ...]:
        return self._all(Pool.monitors)


class Pool(BigipObject, kind="ltm pool"):
    """An LTM pool."""

    __slots__ = ()

    description: Value[str | None] = Value(text)
    load_balancing_mode: Value[str] = Value(text)
    monitors: LinkList[BigipObject] = LinkList("monitor")

    @property
    def members(self) -> PoolMembers:
        return PoolMembers(self, PoolMember)

    @property
    def links(self) -> PoolLinks:
        """The links as configured. A read of them never fails."""
        return PoolLinks(self)


class Rule(BigipObject, kind="ltm rule"):
    """An iRule. An object that its code names has the iRule in ``used_by``."""

    __slots__ = ()


class VirtualLinks(Links):
    """The links of a virtual server, as the configuration has them."""

    __slots__ = ()

    @property
    def default_pool(self) -> LinkState[Pool]:
        return self._one(Virtual.default_pool)

    @property
    def rules(self) -> tuple[LinkState[Rule], ...]:
        return self._all(Virtual.rules)

    @property
    def vlans(self) -> tuple[LinkState[BigipObject], ...]:
        return self._all(Virtual.vlans)


class Virtual(BigipObject, kind="ltm virtual"):
    """A virtual server."""

    __slots__ = ()

    destination: Value[addresses.Destination] = Value(destination, required=True)
    description: Value[str | None] = Value(text)
    enabled: Value[bool] = Value(flag)
    ip_protocol: Value[str] = Value(text)
    source: Value[str] = Value(text)
    default_pool: Link[Pool] = Link()
    rules: LinkList[Rule] = LinkList()
    vlans: LinkList[BigipObject] = LinkList()
    vlans_enabled: Value[bool] = Value(flag)
    """Whether ``vlans`` lists where it listens, or where it does not."""

    @property
    def links(self) -> VirtualLinks:
        """The links as configured. A read of them never fails."""
        return VirtualLinks(self)


class Ltm:
    """The LTM objects of a view or a draft."""

    def __init__(self, source: _Source) -> None:
        self._source = source

    @property
    def virtuals(self) -> Objects[Virtual]:
        return self._source._of_class(Virtual)

    @property
    def pools(self) -> Objects[Pool]:
        return self._source._of_class(Pool)

    @property
    def nodes(self) -> Objects[Node]:
        return self._source._of_class(Node)

    @property
    def rules(self) -> Objects[Rule]:
        return self._source._of_class(Rule)
