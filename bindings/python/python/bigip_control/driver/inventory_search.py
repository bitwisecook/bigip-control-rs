# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Typed criteria for a local search of retained inventory evidence."""

from collections.abc import Sequence
from dataclasses import dataclass
from ipaddress import IPv4Address, IPv6Address
from typing import Literal, TypeAlias

from bigip_control._native import Endpoint
from bigip_control.model.addresses import IPv4Destination, IPv6Destination

InventoryValue: TypeAlias = (
    str | int | bool | IPv4Address | IPv6Address | Endpoint | Sequence["InventoryValue"]
)
InventoryRouteDomain: TypeAlias = int | Literal["any", "unqualified"]
InventoryFieldMatch: TypeAlias = Literal["equals", "text-contains", "opaque-contains", "null", "unset"]


def _tagged_value(value: InventoryValue) -> dict[str, object]:
    if isinstance(value, str):
        return {"type": "text", "value": value}
    if isinstance(value, bool):
        return {"type": "flag", "value": value}
    if isinstance(value, int):
        return {"type": "integer", "value": str(int(value))}
    if isinstance(value, (Endpoint, IPv4Destination, IPv6Destination)):
        return {"type": "endpoint", "value": str(value)}
    if isinstance(value, (IPv4Address, IPv6Address)):
        return {"type": "address", "value": str(value)}
    if isinstance(value, Sequence) and not isinstance(value, (bytes, bytearray, memoryview)):
        return {"type": "list", "value": [_tagged_value(item) for item in value]}
    raise TypeError("expected a typed inventory comparison value")


@dataclass(frozen=True)
class InventoryName:
    """A case-insensitive name search, optionally allowing edits in the name."""

    text: str
    max_edits: int = 0

    def _wire(self) -> dict[str, object]:
        return {"type": "name", "text": self.text, "max_edits": self.max_edits}


@dataclass(frozen=True)
class InventoryField:
    """A comparison on one catalogue field. Typed equality is the default."""

    field: str
    value: InventoryValue | None = None
    match: InventoryFieldMatch = "equals"

    def _wire(self) -> dict[str, object]:
        predicate: dict[str, object] = {"match": self.match}
        if self.match == "equals":
            if self.value is None:
                raise TypeError("use the null comparison to match an explicit null")
            predicate["value"] = _tagged_value(self.value)
        elif self.match in ("text-contains", "opaque-contains"):
            if not isinstance(self.value, str):
                raise TypeError(f"{self.match} requires a text value")
            predicate["value"] = self.value
        elif self.match in ("null", "unset"):
            if self.value is not None:
                raise TypeError(f"{self.match} takes no value")
        else:
            raise ValueError(f"unknown inventory field comparison {self.match!r}")
        return {"type": "field", "field": self.field, "test": predicate}


@dataclass(frozen=True)
class InventoryAddress:
    """Find an IP in a typed address, endpoint or list.

    Use a plain IP and select the route domain separately. A number, including
    zero, matches the written domain. The default searches all domains.
    """

    ip: str | IPv4Address | IPv6Address
    field: str | None = None
    route_domain: InventoryRouteDomain = "any"

    def _wire(self) -> dict[str, object]:
        domain: dict[str, object]
        if isinstance(self.route_domain, int) and not isinstance(self.route_domain, bool):
            domain = {"mode": "exact", "id": self.route_domain}
        elif self.route_domain in ("any", "unqualified"):
            domain = {"mode": self.route_domain}
        else:
            raise TypeError("route_domain must be any, unqualified or an integer")
        return {"type": "address", "ip": str(self.ip), "field": self.field, "route_domain": domain}


InventorySearchCriterion: TypeAlias = InventoryName | InventoryField | InventoryAddress


def _criteria(terms: Sequence[InventorySearchCriterion]) -> list[dict[str, object]]:
    result = []
    for term in terms:
        if not isinstance(term, (InventoryName, InventoryField, InventoryAddress)):
            raise TypeError("expected an inventory search criterion")
        result.append(term._wire())
    return result
