# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The calls that the package itself uses. A program uses the names of
# `bigip_control`, whose types are in `__init__.pyi`.

from collections.abc import Sequence
from typing import Any, Literal, NotRequired, TypedDict

from bigip_control import Endpoint, FieldState, Key, Observation, Providers, TmshDriver, View
from bigip_control.errors import BigipError
from bigip_control.tls_rollout import ConfiguredInventory, HandshakeProof, Rollout

def __getattr__(name: str) -> Any: ...

_TCPRecord = tuple[
    tuple[str, str, str], tuple[Endpoint, Endpoint], int, Literal["absent", "unique", "ambiguous"], int,
    tuple[tuple[Endpoint, Endpoint], Endpoint | None, Endpoint | None] | None,
]
_TLSObservation = tuple[str, str, str, int, bytes, bytes]
_SocketAddress = tuple[str, int, int]

def read_tcp_connection(
    driver: TmshDriver,
    expected: tuple[str, str, str],
    query: tuple[Endpoint, Endpoint],
    *,
    owner: tuple[str, str, Sequence[str]] | None = None,
    listener: tuple[str, str] | None = None,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> _TCPRecord: ...

def observe_tls_listener(
    driver: TmshDriver,
    expected: tuple[str, str, str],
    listener: tuple[str, str],
    *,
    endpoint: str,
    verification_name: str,
    sni: str,
    ca_pem: bytes,
    timeout_ms: int,
    route_domain: int,
    owner: tuple[str, str, Sequence[str]] | None = None,
    leaf_sha256: bytes | None = None,
    providers: Providers | None = None,
) -> tuple[_TLSObservation, _SocketAddress, _SocketAddress, _TCPRecord]: ...

def inventory_rest(
    driver: Any, authority: str, kind: str, partition: str, fields: list[str], page_size: int,
    max_rows: int, providers: Any = None, timeout: float | None = None,
) -> tuple[str, str, str, str, int, list[Observation]]: ...

_InventoryProjection = tuple[str, str, str, list[str], int, int]
_InventoryLinkReason = Literal["not-configured", "not-found", "not-loaded"]

def inventory_snapshot_rest(
    driver: Any, projections: list[_InventoryProjection], providers: Any = None,
    timeout: float | None = None,
) -> _ProjectedSnapshot: ...

def inventory_set_rest(
    driver: Any, projections: list[_InventoryProjection], providers: Any = None,
    timeout: float | None = None,
) -> _InventorySet: ...

class _InventorySet:
    def refresh(self, scopes: list[tuple[str, str]], timeout: float | None = None) -> None: ...
    def snapshot(self, timeout: float | None = None) -> _ProjectedSnapshot: ...
    def projection(self, kind: str, partition: str) -> tuple[str, str, str, str, int, list[Observation]]: ...

class _ProjectedSnapshot:
    @property
    def view(self) -> View: ...
    @property
    def member(self) -> str: ...
    @property
    def version(self) -> str: ...
    @property
    def build(self) -> str: ...
    @property
    def read_at_ms(self) -> int: ...
    def link(self, key: Key[Any], field: str) -> tuple[Any | None, _InventoryLinkReason | None]: ...
    def scan(
        self, kind: str, partition: str | None = None, fields: list[str] | None = None,
        timeout: float | None = None,
    ) -> InventoryScan: ...
    def search(self, query: str, timeout: float | None = None) -> InventoryScan: ...

class InventoryCursor: ...

class InventoryPage:
    @property
    def rows(self) -> tuple[Observation, ...]: ...
    @property
    def next(self) -> InventoryCursor | None: ...

class InventoryScan:
    @property
    def has_coverage(self) -> bool: ...
    def shares_revision(self, other: InventoryScan) -> bool: ...
    def page(
        self, limit: int, *, after: InventoryCursor | None = None, timeout: float | None = None,
    ) -> InventoryPage: ...

class Followed:
    @property
    def name(self) -> str | None: ...
    @property
    def reason(self) -> str | None: ...
    def node(self) -> Node: ...

class Node:
    @property
    def key(self) -> Key[Any]: ...
    @property
    def kind(self) -> str: ...
    @property
    def name(self) -> str | None: ...
    @property
    def parent(self) -> Node | None: ...
    @property
    def observation(self) -> Observation | None: ...
    def value(self, field: str) -> object: ...
    def state(self, field: str) -> FieldState: ...
    def link(self, field: str) -> Followed: ...
    def links(
        self, field: str, through: str | None = None, kind: str | None = None
    ) -> list[Followed]: ...
    def parts(self, kind: str) -> list[tuple[str, Node]]: ...
    def users(self) -> tuple[list[tuple[Node, str]], bool]: ...
    def is_pair(self, key: Node) -> bool: ...
    def variable(self, default: bool) -> tuple[str, bool | int | str | None]: ...
    def permits(self) -> tuple[str, list[str], int | None, int | None, str]: ...

Shape = Literal[
    "text", "integer", "integer-or-word", "flag", "switch", "words", "time", "address", "endpoint",
    "network", "link", "link-or-word", "links", "list", "attachments", "parts",
    "block", "block-list", "block-map", "monitors",
]

class InterfaceField(TypedDict):
    name: str
    id: str
    shape: Shape
    doc: str
    clear: NotRequired[str]
    part: NotRequired[str]
    managed: NotRequired[bool]
    to: NotRequired[list[str]]
    filter: NotRequired[str]
    through: NotRequired[str]
    switch: NotRequired[tuple[str, str]]
    items: NotRequired[Literal["text", "integer", "address", "network"]]
    word_class: NotRequired[str]
    closed: NotRequired[bool]
    words: NotRequired[list[tuple[str, str]]]

def interface_class(kind: str) -> tuple[str, str] | None: ...
def interface_module(
    module: str,
) -> list[tuple[str, str, str, str, str | None, list[InterfaceField]]]: ...
class DocumentMember(TypedDict):
    name: str
    id: str
    doc: str
    word_class: NotRequired[str]
    words: NotRequired[list[tuple[str, str]]]

class DocumentClass(TypedDict):
    name: str
    id: str
    doc: str
    above: str | None
    others: Literal["objects", "entries"] | None
    native: list[Literal["object", "native_objects", "view"]]
    members: list[DocumentMember]

def document_module(engine: str) -> list[DocumentClass]: ...
def document_natives(
    engine: str, document: str
) -> tuple[View, dict[str, list[Key[Any] | BigipError]]]: ...
def view_named(view: View, kinds: list[str], path: str) -> Any: ...
def member_name(pool: Key[Any], name: str) -> str: ...


class _LogReader:
    def __init__(self, source: str, authority: str, member: str, version: str, build: str) -> None: ...
    def push(self, data: bytes, received_at_us: int) -> list[tuple[str, str | None, Key | None, str | None]]: ...
    def interrupted(self, received_at_us: int) -> tuple[str, str | None, Key | None, str | None]: ...
_TLSServingPath = tuple[str, str, str, str | None, str | None]

def probe_tls_handshake(
    endpoint: str,
    verification_name: str,
    sni: str,
    ca_pem: bytes,
    timeout_ms: int,
) -> tuple[str, str, str, int, bytes, bytes]: ...

def verify_tls_rollout(
    request: Rollout, inventory: ConfiguredInventory, proofs: Sequence[HandshakeProof], now: int,
) -> tuple[str, str, str, int, bool, list[str], list[tuple[_TLSServingPath, str]]]: ...
