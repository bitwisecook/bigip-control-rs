# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Native IP addresses with the route domain and port of BIG-IP.

Each class is a subclass of an :mod:`ipaddress` class, thus
``destination in ip_network(...)`` works. ``ip`` gives the plain address. An
address of these classes is never equal to a plain address, as with
``IPv4Interface``.
"""

from __future__ import annotations

from dataclasses import dataclass
from functools import total_ordering
from ipaddress import (
    IPv4Address, IPv4Network, IPv6Address, IPv6Network, ip_address, ip_network,
)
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

    # Python calculates these values from the text, and this text is not a plain address.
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
    __eq__ = _Scoped.__eq__
    __hash__ = _Scoped.__hash__

    def __init__(self, ip: IPv4Address | str, route_domain: int | None = None) -> None:
        IPv4Address.__init__(self, ip)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv4Address:
        return IPv4Address(int(self))


class ScopedIPv6Address(_Scoped, IPv6Address):
    """An IPv6 address in a route domain."""

    __slots__ = ("route_domain",)
    __eq__ = _Scoped.__eq__
    __hash__ = _Scoped.__hash__

    def __init__(self, ip: IPv6Address | str, route_domain: int | None = None) -> None:
        IPv6Address.__init__(self, ip)
        self.route_domain = route_domain

    @property
    def ip(self) -> IPv6Address:
        return IPv6Address(int(self))


class IPv4Destination(_Ported, IPv4Address):
    """An IPv4 address and port, with an optional route domain."""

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
    """An IPv6 address and port, with an optional route domain."""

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
    """Return an IPv4 or IPv6 address with its route domain."""
    plain = ip_address(ip)
    if isinstance(plain, IPv4Address):
        return ScopedIPv4Address(plain, route_domain)
    return ScopedIPv6Address(plain, route_domain)


def destination(
    ip: PlainAddress | str, port: int, route_domain: int | None = None
) -> Destination:
    """Return an IPv4 or IPv6 destination."""
    plain = ip_address(ip)
    if isinstance(plain, IPv4Address):
        return IPv4Destination(plain, port, route_domain)
    return IPv6Destination(plain, port, route_domain)


def parse_address(text: str) -> Address:
    """Return the address of a BIG-IP text, such as ``10.0.0.1%2`` or ``any6``."""
    ip, _, domain = text.partition("%")
    ip = {"any": "0.0.0.0", "any6": "::"}.get(ip, ip)
    return scoped_address(ip, int(domain) if domain else None)


@dataclass(frozen=True, slots=True)
class ProbeTarget:
    """Where a monitor sends its probes, such as ``*:80`` or ``192.0.2.5:*``.

    An ``address`` of ``None`` is the one of the member or the node that uses the
    monitor. A ``port`` of ``None`` is the one of the member. A ``bare`` target has
    no port in its text, such as ``*`` for a monitor of the type ``icmp``.
    """

    address: Address | None = None
    port: Port | None = None
    bare: bool = False

    def __post_init__(self) -> None:
        if self.port is not None:
            if self.bare:
                raise ValueError("a target without a port in its text has no port")
            object.__setattr__(self, "port", Port(self.port))

    @classmethod
    def parse(cls, text: str) -> ProbeTarget:
        """Return the target of a BIG-IP text."""
        leaf = text.rpartition("/")[2]
        six = leaf.startswith("*.") or leaf.count(":") > 1
        host, separator, port = leaf.rpartition("." if six else ":")
        if not separator:
            return cls(None if leaf == "*" else parse_address(leaf), bare=True)
        return cls(
            None if host == "*" else parse_address(host),
            None if port == "*" else Port(int(port)),
        )

    def __str__(self) -> str:
        host = "*" if self.address is None else str(self.address)
        if self.bare:
            return host
        separator = ":" if self.address is None or self.address.version == 4 else "."
        return f"{host}{separator}{'*' if self.port is None else int(self.port)}"


@dataclass(frozen=True, slots=True)
class Network:
    """An address and the number of its fixed bits, such as ``10.0.0.0%5/8``.

    It keeps the bits of a host. ``address in network`` compares the bits, and
    does not compare the route domain. A ``bare`` network has no length in its
    text, such as ``10.0.0.1`` or ``any``. BIG-IP keeps ``10.0.0.1`` and
    ``10.0.0.1/32`` as two entries of a list, so they are not equal.
    """

    address: Address
    length: int
    bare: bool = False

    @classmethod
    def parse(cls, text: str) -> Network:
        """Return the network of a BIG-IP text. A text without a length is one
        address, and ``any`` is every address."""
        address, separator, length = text.partition("/")
        parsed = parse_address(address)
        most = parsed.max_prefixlen
        if not separator:
            return cls(parsed, 0 if address.startswith("any") else most, bare=True)
        if not length.isdecimal() or int(length) > most:
            raise ValueError(f"{text!r} is not a network")
        return cls(parsed, int(length))

    @property
    def network(self) -> IPv4Network | IPv6Network:
        """The network without the route domain and without the bits of a host."""
        return ip_network(f"{self.address.ip}/{self.length}", strict=False)

    def __contains__(self, address: PlainAddress) -> bool:
        return address in self.network

    def __str__(self) -> str:
        if self.bare and self.length == self.address.max_prefixlen:
            return str(self.address)
        if self.bare and not self.length and self.address.ip.is_unspecified:
            domain = self.address.route_domain
            any_ = "any" if self.address.version == 4 else "any6"
            return any_ if domain is None else f"{any_}%{domain}"
        return f"{self.address}/{self.length}"
