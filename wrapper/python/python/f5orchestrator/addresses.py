# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Native IP addresses with the parts that BIG-IP adds.

Each class extends Python's own address, so ``destination in ip_network(...)``
works. ``ip`` gives the plain address. Like Python's ``IPv4Interface``, an
address here is never equal to a plain one, even if their digits are the same.
"""

from __future__ import annotations

from functools import total_ordering
from ipaddress import IPv4Address, IPv6Address, ip_address
from typing import Any, TypeAlias, Union

PlainAddress: TypeAlias = Union[IPv4Address, IPv6Address]


class Port(int):
    """A port number. Zero matches every port."""

    def __new__(cls, number: int) -> Port:
        if isinstance(number, bool) or not 0 <= number <= 65535:
            raise ValueError(f"{number!r} is not a port")
        return super().__new__(cls, number)

    @property
    def is_any(self) -> bool:
        return self == 0


@total_ordering
class _Scoped:
    """What every address here adds: a route domain, and perhaps a port."""

    __slots__ = ()

    route_domain: int | None

    @property
    def ip(self) -> Any:
        raise NotImplementedError

    def _parts(self) -> tuple[object, ...]:
        return (self.ip, self.route_domain)

    def _key(self) -> tuple[int, ...]:
        domain = -1 if self.route_domain is None else self.route_domain
        return (self.ip.version, int(self.ip), domain, getattr(self, "port", -1))

    def __eq__(self, other: object) -> bool:
        if type(other) is type(self):
            return self._key() == other._key()
        return False if isinstance(other, (IPv4Address, IPv6Address)) else NotImplemented

    def __lt__(self, other: Any) -> bool:
        return self._key() < other._key() if type(other) is type(self) else NotImplemented

    def __hash__(self) -> int:
        return hash(self._key())

    def __add__(self, number: int) -> Any:
        return type(self)(self.ip + number, *self._parts()[1:])

    def __sub__(self, number: int) -> Any:
        return type(self)(self.ip - number, *self._parts()[1:])

    def __reduce__(self) -> Any:
        return type(self), self._parts()

    def __str__(self) -> str:
        domain = "" if self.route_domain is None else f"%{self.route_domain}"
        return f"{self.ip}{domain}"

    def __repr__(self) -> str:
        return f"{type(self).__name__}({str(self)!r})"

    # Python works these out from the text, which is not a plain address here.
    @property
    def exploded(self) -> str:
        return self.ip.exploded

    @property
    def compressed(self) -> str:
        return self.ip.compressed

    @property
    def reverse_pointer(self) -> str:
        return self.ip.reverse_pointer


class _Ported(_Scoped):
    __slots__ = ()

    port: Port

    def _parts(self) -> tuple[object, ...]:
        return (self.ip, self.port, self.route_domain)

    def __str__(self) -> str:
        separator = "." if self.ip.version == 6 else ":"
        return f"{super().__str__()}{separator}{int(self.port)}"


class ScopedIPv4Address(_Scoped, IPv4Address):
    """An IPv4 address in a route domain."""

    __slots__ = ("route_domain",)

    def __init__(self, ip: IPv4Address | str, route_domain: int | None = None) -> None:
        IPv4Address.__init__(self, ip)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv4Address:
        return IPv4Address(int(self))


class ScopedIPv6Address(_Scoped, IPv6Address):
    """An IPv6 address in a route domain."""

    __slots__ = ("route_domain",)

    def __init__(self, ip: IPv6Address | str, route_domain: int | None = None) -> None:
        IPv6Address.__init__(self, ip)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv6Address:
        return IPv6Address(int(self))


class IPv4Destination(_Ported, IPv4Address):
    """An IPv4 address and port."""

    __slots__ = ("port", "route_domain")

    def __init__(
        self, ip: IPv4Address | str, port: int, route_domain: int | None = None
    ) -> None:
        IPv4Address.__init__(self, ip)
        self.port = Port(port)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv4Address:
        return IPv4Address(int(self))


class IPv6Destination(_Ported, IPv6Address):
    """An IPv6 address and port."""

    __slots__ = ("port", "route_domain")

    def __init__(
        self, ip: IPv6Address | str, port: int, route_domain: int | None = None
    ) -> None:
        IPv6Address.__init__(self, ip)
        self.port = Port(port)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv6Address:
        return IPv6Address(int(self))


Address: TypeAlias = Union[ScopedIPv4Address, ScopedIPv6Address]
Destination: TypeAlias = Union[IPv4Destination, IPv6Destination]


def scoped_address(ip: PlainAddress | str, route_domain: int | None = None) -> Address:
    """An address of either family."""
    plain = ip_address(ip)
    if isinstance(plain, IPv4Address):
        return ScopedIPv4Address(plain, route_domain)
    return ScopedIPv6Address(plain, route_domain)


def destination(
    ip: PlainAddress | str, port: int, route_domain: int | None = None
) -> Destination:
    """A destination of either family."""
    plain = ip_address(ip)
    if isinstance(plain, IPv4Address):
        return IPv4Destination(plain, port, route_domain)
    return IPv6Destination(plain, port, route_domain)
