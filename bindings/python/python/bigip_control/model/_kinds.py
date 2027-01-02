# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The base of the generated classes of the model.

``bigip-control-generate python`` writes one module for each module of the
catalogue, such as :mod:`bigip_control.model.ltm`. A view gives the objects,
and each property has the type of its field::

    view = device.load(ltm.Virtual, follow=["default_pool.members"])
    server = view.all(ltm.Virtual)["/Common/web"]
    server.default_pool.members["/Common/web1:80"].ratio

    edit = tx.edit(server.default_pool)
    edit.min_active_members = 2
    edit.members["web1:80"].ratio = 5
    edit.clear_description()

A property gives ``None`` when the field is not set. A field that the load did
not read, or that the source does not give, raises an error of
:mod:`bigip_control.errors`, so an absent value never looks empty.
"""

from __future__ import annotations

import importlib
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass
from datetime import datetime, timezone
from enum import StrEnum
from functools import cache
from types import MappingProxyType
from typing import TYPE_CHECKING, Any, ClassVar, Generic, TypeAlias, TypeVar, cast, overload

from bigip_control import errors
from bigip_control.model import addresses, parse_monitor_policy

if TYPE_CHECKING:
    from typing_extensions import Self

    from bigip_control import FieldState, Key, Observation, Transaction
    from bigip_control._native import Followed, InterfaceField, Node

T = TypeVar("T")
O = TypeVar("O", bound="Object")
K = TypeVar("K", bound="Object")
E = TypeVar("E", bound="Edit")
O_co = TypeVar("O_co", bound="Object", covariant=True)


VariableValue: TypeAlias = "bool | int | str | addresses.Address | OutsideRange | None"
"""The typed value of a database variable. A word and ports are text."""


class Word(StrEnum):
    """One of the words of a field.

    A device of a later version can give a word that is not in the catalogue. A
    read then makes a member for it, whose ``is_known`` is false.
    """

    @classmethod
    def _missing_(cls, value: object) -> Self | None:
        if not isinstance(value, str):
            return None
        member = str.__new__(cls, value)
        member._name_ = value
        member._value_ = value
        return member

    @property
    def is_known(self) -> bool:
        """Whether the catalogue has the word."""
        return self.value in type(self)._value2member_map_


class Reason(StrEnum):
    """Why a link leads to no object."""

    NOT_CONFIGURED = "not-configured"
    NOT_FOUND = "not-found"
    NOT_LOADED = "not-loaded"


# The conversions from the value of an observation to a property.


def _text(value: object) -> str:
    return value if isinstance(value, str) else str(value)


def _integer(value: object) -> int:
    return int(value) if isinstance(value, int) else int(_text(value))


def _integer_or_word(value: object) -> int | str:
    try:
        return _integer(value)
    except ValueError:
        return _text(value)


_TRUE = frozenset(("true", "yes", "enabled", "enable"))


def _flag(value: object) -> bool:
    return bool(value) if isinstance(value, int) else _text(value).lower() in _TRUE


def _time(value: object) -> datetime:
    return datetime.fromtimestamp(_integer(value), timezone.utc)


def _endpoint(value: object) -> addresses.Destination:
    text = _text(value).rsplit("/", 1)[-1]
    # IPv6 uses `.` before the port, and IPv4 uses `:`.
    separator = "." if text.count(":") > 1 else ":"
    host, _, port = text.rpartition(separator)
    ip, _, domain = host.partition("%")
    return addresses.destination(ip, int(port), int(domain) if domain else None)


def _list(item: Callable[[str], object]) -> Callable[[object], tuple[object, ...]]:
    # An item that does not fit stays text, such as ``ALL`` between networks.
    def convert(text: str) -> object:
        try:
            return item(text)
        except ValueError:
            return text

    def read(value: object) -> tuple[object, ...]:
        if isinstance(value, (list, tuple)):
            return tuple(convert(_text(item)) for item in value)
        text = _text(value)
        return () if text in ("", "none") else (convert(text),)

    return read


_ITEMS: dict[str, Callable[[str], object]] = {
    "text": str,
    "integer": int,
    "address": addresses.parse_address,
    "network": addresses.Network.parse,
}
"""The conversion of an item of a list."""


_READ: dict[str, Callable[[object], object]] = {
    "integer": _integer,
    "integer-or-word": _integer_or_word,
    "flag": _flag,
    "switch": _flag,
    "time": _time,
    "address": lambda value: addresses.parse_address(_text(value)),
    "endpoint": _endpoint,
    "network": lambda value: addresses.Network.parse(_text(value)),
    "target": lambda value: addresses.ProbeTarget.parse(_text(value)),
}
"""The conversion of each shape that is not text."""


def _convert(node: Node, id: str, value: object, convert: Callable[[object], T]) -> T:
    try:
        return convert(value)
    except (ValueError, OverflowError):
        message = f"{node.kind} {id}: {value} does not fit the field"
        raise errors.InvalidError(
            errors._local("invalid", "bigip.view.not-recognised", message)
        ) from None


# The properties of a class. Each has the documentation of its field for help(),
# which an instance with slots cannot have.


class _Property(Generic[T]):
    def __init__(self, id: str, doc: str) -> None:
        self.id = id
        self.__doc__ = doc

    def read(self, node: Node) -> T:
        raise NotImplementedError

    @overload
    def __get__(self, obj: None, owner: type[Any] | None = None) -> Self: ...
    @overload
    def __get__(self, obj: _Holder, owner: type[Any] | None = None) -> T: ...
    def __get__(self, obj: _Holder | None, owner: type[Any] | None = None) -> Self | T:
        return self if obj is None else self.read(obj._node)

    def __set__(self, obj: _Holder, value: object) -> None:
        raise AttributeError(f"{self.id} is read-only here: change it through tx.edit")


class _Value(_Property[T | None]):
    def __init__(self, id: str, doc: str, read: Callable[[object], T]) -> None:
        super().__init__(id, doc)
        self._read = read

    def read(self, node: Node) -> T | None:
        value = node.value(self.id)
        return None if value is None else _convert(node, self.id, value, self._read)


class _Target(_Property["Object | str | None"]):
    def __init__(self, id: str, doc: str, word: bool) -> None:
        super().__init__(id, doc)
        self._word = word

    def read(self, node: Node) -> Object | str | None:
        link = node.link(self.id)
        if link.reason != Reason.NOT_CONFIGURED:
            return _typed(link.node())
        value = _text(node.value(self.id) or "none") if self._word else "none"
        return None if value == "none" else value


class _Targets(_Property["Links[Object]"]):
    def __init__(self, id: str, doc: str, through: str | None, kind: str | None) -> None:
        super().__init__(id, doc)
        self._through = through
        self._kind = kind

    def read(self, node: Node) -> Links[Object]:
        return Links(node, self.id, self._through, self._kind)


class _Monitors(_Property["MonitorRule | None"]):
    def read(self, node: Node) -> MonitorRule | None:
        value = node.value(self.id)
        return None if value is None else MonitorRule(node, self.id, _text(value))


class _Parts(_Property["Mapping[str, Object]"]):
    def __init__(self, id: str, doc: str, kind: str) -> None:
        super().__init__(id, doc)
        self._kind = kind

    def read(self, node: Node) -> Mapping[str, Object]:
        part = class_of(self._kind)
        return MappingProxyType({name: part(found) for name, found in node.parts(self.id, self._kind)})


class _Blocks(_Property["tuple[Object, ...]"]):
    def __init__(self, id: str, doc: str, kind: str) -> None:
        super().__init__(id, doc)
        self._kind = kind

    def read(self, node: Node) -> tuple[Object, ...]:
        block = class_of(self._kind)
        return tuple(block(found) for _, found in node.parts(self.id, self._kind))


class _Block(_Property["Object | None"]):
    def __init__(self, id: str, doc: str, kind: str) -> None:
        super().__init__(id, doc)
        self._kind = kind

    def read(self, node: Node) -> Object | None:
        found = node.parts(self.id, self._kind)
        return class_of(self._kind)(found[0][1]) if found else None


class _State(_Property["Link[Object]"]):
    def read(self, node: Node) -> Link[Object]:
        return Link(node.link(self.id))


class _States(_Property["tuple[Link[Object], ...]"]):
    def __init__(self, id: str, doc: str, kind: str | None) -> None:
        super().__init__(id, doc)
        self._kind = kind

    def read(self, node: Node) -> tuple[Link[Object], ...]:
        return tuple(Link(link) for link in node.links(self.id, kind=self._kind))


# The links.


class Link(Generic[O_co]):
    """The state of one link: its name, and the object or the reason for none."""

    __slots__ = ("_link",)
    __match_args__ = ("name", "reason")

    def __init__(self, link: Followed) -> None:
        self._link = link

    @property
    def name(self) -> str | None:
        """The full path of the target, also of one that is not there."""
        return self._link.name

    @property
    def reason(self) -> Reason | None:
        """Why the link leads to no object, or ``None``."""
        reason = self._link.reason
        return None if reason is None else Reason(reason)

    def get(self) -> O_co:
        """The object. A link that leads to no object raises its error."""
        return cast(O_co, _typed(self._link.node()))

    def __repr__(self) -> str:
        return f"<Link {self.name} {self.reason or 'found'}>"


class Links(Sequence[O_co]):
    """The objects that a field links to, in the order of the device.

    An object that is not in the view raises its error when the program gets to
    it. The property of the same name in ``links`` shows each link with its state.
    """

    __slots__ = ("_node", "_id", "_through", "_kind", "_found")

    def __init__(self, node: Node, id: str, through: str | None, kind: str | None) -> None:
        self._node = node
        self._id = id
        self._through = through
        self._kind = kind
        self._found = node.links(id, through, kind)

    def of(self, kind: type[K]) -> Links[K]:
        """The objects of one kind, such as the client SSL profiles.

        An object that the load did not read is an error only if it can have
        this kind.
        """
        return Links(self._node, self._id, self._through, kind.KIND)

    @property
    def names(self) -> tuple[str, ...]:
        """The full path of each object, also of one that the load did not read."""
        return tuple(link.name for link in self._found if link.name is not None)

    def __len__(self) -> int:
        return len(self._found)

    def __iter__(self) -> Iterator[O_co]:
        return (cast(O_co, _typed(link.node())) for link in self._found)

    @overload
    def __getitem__(self, index: int) -> O_co: ...
    @overload
    def __getitem__(self, index: slice) -> tuple[O_co, ...]: ...
    def __getitem__(self, index: int | slice) -> O_co | tuple[O_co, ...]:
        if isinstance(index, slice):
            return tuple(cast(O_co, _typed(link.node())) for link in self._found[index])
        return cast(O_co, _typed(self._found[index].node()))

    def __repr__(self) -> str:
        return f"<Links {self._id} {list(self.names)}>"


class MonitorRule:
    """The rule that tells which monitors must succeed.

    ``str()`` gives the text, such as ``/Common/http and /Common/tcp``.
    """

    __slots__ = ("_node", "_id", "_rule")

    def __init__(self, node: Node, id: str, rule: str) -> None:
        self._node = node
        self._id = id
        self._rule = rule

    @property
    def monitors(self) -> Links[Object]:
        """Each monitor of the rule."""
        return Links(self._node, self._id, None, None)

    @property
    def mode(self) -> str:
        """``all_of``, ``at_least``, ``disabled`` or ``inherit``."""
        return parse_monitor_policy(self._rule).mode

    @property
    def minimum(self) -> int | None:
        """The number of monitors that must succeed, or ``None`` for each of them."""
        return parse_monitor_policy(self._rule).minimum

    def __str__(self) -> str:
        return self._rule

    def __eq__(self, other: object) -> bool:
        return self._rule == other._rule if isinstance(other, MonitorRule) else NotImplemented

    def __hash__(self) -> int:
        return hash(self._rule)

    def __repr__(self) -> str:
        return f"<MonitorRule {self._rule}>"


@dataclass(frozen=True, slots=True)
class User:
    """An object that uses another one, and the field that has the link."""

    object: Object
    """The object with the link. The user of a certificate is an entry of a
    profile, and ``owner`` gives that profile."""
    field: str
    """The catalogue name of the field of the link."""

    @property
    def owner(self) -> Object:
        """The object that has the user as a part, or the user itself."""
        owner = self.object
        while (parent := owner.parent) is not None:
            owner = parent
        return owner


class Users(Sequence[User]):
    """Each object of the view that links to an object."""

    __slots__ = ("_users", "complete")

    complete: bool
    """Whether the load read every kind that can use the object. If not, an
    empty list does not prove that nothing uses it."""

    def __init__(self, users: Iterable[User], complete: bool) -> None:
        self._users = tuple(users)
        self.complete = complete

    def __len__(self) -> int:
        return len(self._users)

    @overload
    def __getitem__(self, index: int) -> User: ...
    @overload
    def __getitem__(self, index: slice) -> tuple[User, ...]: ...
    def __getitem__(self, index: int | slice) -> User | tuple[User, ...]:
        return self._users[index]

    def __repr__(self) -> str:
        return f"<Users {list(self._users)} complete={self.complete}>"


# The objects.


class _Holder:
    __slots__ = ("_node",)

    def __init__(self, node: Node) -> None:
        self._node = node


class ObjectLinks(_Holder):
    """The state of each link of an object. No property here raises an error for
    a link that leads to no object."""

    __slots__ = ()


class Object(_Holder):
    """An object of a view. ``view.all``, ``view.get`` and the links give it."""

    __slots__ = ()
    __match_args__ = ("name",)

    KIND: ClassVar[str] = ""
    """The kind, such as ``ltm/pool``."""
    ACCESS: ClassVar[str] = "refer"
    """``manage``, ``read`` or ``refer``."""
    _LINKS: ClassVar[type[ObjectLinks]] = ObjectLinks

    def __init__(self, node: Node) -> None:
        if self.KIND and node.kind != self.KIND:
            raise TypeError(f"{type(self).__name__} reads {self.KIND}, not {node.kind}")
        super().__init__(node)

    @property
    def ref(self) -> Key[Self]:
        """The name of the object with its kind, for a call that takes a key."""
        return self._node.key

    @property
    def name(self) -> str:
        """The full path, such as ``/Common/web``. It is empty for the only
        object of its kind, such as the settings of the device."""
        return self._node.name or ""

    @property
    def parent(self) -> Object | None:
        """The object that has this one as a part, or ``None``."""
        parent = self._node.parent
        return None if parent is None else _typed(parent)

    @property
    def links(self) -> ObjectLinks:
        """Each link of the object with its state."""
        return self._LINKS(self._node)

    @property
    def used_by(self) -> Users:
        """Each object of the view that links to this one."""
        users, complete = self._node.users()
        return Users((User(_typed(user), field) for user, field in users), complete)

    @property
    def observation(self) -> Observation | None:
        """The facts of the load, or ``None`` if it did not read the object."""
        return self._node.observation

    def field_state(self, field: str) -> FieldState:
        """The state of a field by its catalogue name, such as ``default-pool``."""
        return self._node.state(field)

    def __eq__(self, other: object) -> bool:
        return self._node == other._node if isinstance(other, Object) else NotImplemented

    def __hash__(self) -> int:
        return hash(self._node)

    def __repr__(self) -> str:
        module = type(self).__module__.rpartition(".")[2]
        shown = f"{module}.{type(self).__name__}" if self.KIND else self._node.kind
        parent = self.parent
        return f"<{shown} {self.name}>" if parent is None else f"<{shown} {self.name} of {parent.name}>"


class Certificate(Object):
    """The part of ``sys.FileSslCert`` that no field has."""

    __slots__ = ()

    def matches(self, key: Object) -> bool:
        """Whether the key belongs to the certificate: both have the same public key.

        It raises an error if the source does not give one of the two public
        keys, or if the key has a passphrase.
        """
        if key.KIND != "sys/file/ssl-key":
            raise TypeError(f"matches takes a sys.FileSslKey, not {key!r}")
        return self._node.is_pair(key._node)


@dataclass(frozen=True, slots=True)
class OutsideRange:
    """A value that a database variable has and that its range does not permit."""

    text: str


@dataclass(frozen=True, slots=True)
class VariableRange:
    """The values that the device permits for a database variable."""

    type: str
    """``words``, ``integer``, ``text``, ``address``, ``ports``, or ``other`` for a
    range that the library does not know."""
    words: tuple[str, ...]
    """The words, for the type ``words``."""
    min: int | None
    """The smallest number, or the smallest number of characters of a text."""
    max: int | None
    """The largest number, or the largest number of characters of a text."""
    text: str
    """The range as text, for a person."""


class Variable(Object):
    """The part of ``sys.Db`` that no field has. ``value`` and ``default_value``
    are the text of the device."""

    __slots__ = ()

    def _typed(self, default: bool) -> VariableValue:
        type, value = self._node.variable(default)
        if type == "address":
            return addresses.parse_address(_text(value))
        return OutsideRange(_text(value)) if type == "outside" else value

    @property
    def typed_value(self) -> VariableValue:
        """The value in its own type, or ``None`` for no value.

        It raises an error for a secret, and if the source does not give the
        range, such as an SCF.
        """
        return self._typed(False)

    @property
    def typed_default(self) -> VariableValue:
        """The default of the device in its own type. It raises an error as
        ``typed_value`` does."""
        return self._typed(True)

    @property
    def permits(self) -> VariableRange:
        """The values that the device permits, also for a secret."""
        type, words, least, most, text = self._node.permits()
        return VariableRange(type, tuple(words), least, most, text)


_BASES: dict[str, type[Object]] = {"sys/db": Variable, "sys/file/ssl-cert": Certificate}


@cache
def class_of(kind: str) -> type[Object]:
    """The class of a kind. A kind that the catalogue does not have gives
    :class:`Object`."""
    from bigip_control import _native

    found = _native.interface_class(kind)
    if found is None:
        return Object
    module, name = found
    return cast(
        "type[Object]", getattr(importlib.import_module(f"bigip_control.model.{module}"), name)
    )


def _typed(node: Node) -> Object:
    return class_of(node.kind)(node)


# The edits.


def _native(value: object) -> object:
    """The value that a transaction takes."""
    if isinstance(value, bool | int):
        return value
    return str(value)


def _name(id: str, to: Sequence[str], value: object) -> str:
    """The full path of an object, a key or a path, with a check of its kind."""
    from bigip_control import _native as native

    if isinstance(value, Object):
        value = value.ref
    if not isinstance(value, native.Key):
        return _text(value)
    if to and value.kind not in to:
        raise TypeError(f"{id} takes {' or '.join(to)}, not {value.kind}")
    return value.name or ""


def _known(field: InterfaceField, words: type[Word], value: str) -> str:
    member = words(value)
    if field["closed"] and not member.is_known:
        raise ValueError(f"{field['id']} takes one of {', '.join(words)}, not {value!r}")
    return member.value


def _writer(field: InterfaceField, word: type[Word] | None) -> Callable[[Any], object]:
    """The conversion of the value of a property to that of a transaction."""
    id = field["id"]
    to = field.get("to", ())

    def flag(value: object) -> bool:
        if not isinstance(value, bool):
            raise TypeError(f"{id} takes True or False, not {value!r}")
        return value

    match field["shape"]:
        case "flag":
            return flag
        case "switch":
            on, off = field["switch"]
            return lambda value: on if flag(value) else off
        case "words":
            assert word is not None
            words = word

            return lambda value: _known(field, words, value)
        case "link" | "link-or-word":
            return lambda value: _name(id, to, value)
        case "links":

            def names(value: Iterable[object]) -> list[str]:
                if isinstance(value, str):
                    raise TypeError(f"{id} takes a list")
                return [_name(id, to, item) for item in value]

            return names
        case "list":

            def items(value: Iterable[object]) -> list[object]:
                if isinstance(value, str):
                    raise TypeError(f"{id} takes a list")
                if word is not None:
                    return [_known(field, word, _text(item)) for item in value]
                return [item if isinstance(item, int) else _text(item) for item in value]

            return items
        case "monitors":
            return lambda value: _name(id, to, value)
        case "time":
            return lambda value: int(value.timestamp())
        case _:
            return _native


class _EditProperty(Generic[T]):
    # An assignment sets the value in the transaction. A read gives the value
    # that the transaction sets, or None.
    def __init__(
        self, id: str, doc: str, read: Callable[[object], T], write: Callable[[Any], object]
    ) -> None:
        self.id = id
        self.__doc__ = doc
        self._read = read
        self._write = write

    def __get__(self, obj: Edit | None, owner: type[Any] | None = None) -> Self | T | None:
        if obj is None:
            return self
        value = obj._tx.edited(obj._key, [*obj._path, self.id])
        return None if value is None else self._read(value)

    def __set__(self, obj: Edit, value: object) -> None:
        if value is None:
            raise TypeError(f"None cannot set {self.id}: call its clear_ method")
        obj._tx.set(obj._key, [*obj._path, self.id], self._write(value))  # type: ignore[arg-type]


class PartsEdit(Generic[E]):
    """The parts of an edited object, by name."""

    __slots__ = ("_owner", "_id", "_part")

    def __init__(self, owner: Edit, id: str, part: type[E]) -> None:
        self._owner = owner
        self._id = id
        self._part = part

    def _full(self, name: str) -> str:
        from bigip_control import _native

        # Only a member of a pool has the partition of its pool.
        return (
            _native.member_name(self._owner._key, name) if self._part.KIND in _MEMBERS else name
        )

    def __getitem__(self, name: str) -> E:
        """The edit of one part, by its full name. The name of a member can be
        short, and is then in the partition of the pool."""
        owner = self._owner
        return self._part(owner._tx, owner._key, (*owner._path, self._id, self._full(name)))

    def __delitem__(self, name: str) -> None:
        """Removes one part, and leaves the others."""
        self._owner._tx.delete(self._owner._key.part(self._part.KIND, self._full(name)))


_MEMBERS = frozenset(("ltm/pool/members",))


class _PartsEditProperty(Generic[E]):
    def __init__(self, id: str, doc: str, kind: str) -> None:
        self.id = id
        self.__doc__ = doc
        self._kind = kind

    def __get__(self, obj: Edit | None, owner: type[Any] | None = None) -> Self | PartsEdit[E]:
        if obj is None:
            return self
        return PartsEdit(obj, self.id, cast("type[E]", _edit_class(self._kind)))

    def __set__(self, obj: Edit, value: object) -> None:
        raise AttributeError(f"{self.id}: change one part, such as edit.{self.id}[name]")


class Edit:
    """The changes to one object, held in a transaction. ``tx.edit`` gives it."""

    __slots__ = ("_tx", "_key", "_path")

    KIND: ClassVar[str] = ""

    def __init__(self, tx: Transaction, key: Key[Any] | Object, path: tuple[str, ...] = ()) -> None:
        key = key.ref if isinstance(key, Object) else key
        if not path and key.kind != self.KIND:
            raise TypeError(f"{type(self).__name__} edits {self.KIND}, not {key.kind}")
        self._tx = tx
        self._key = key
        self._path = path

    @property
    def ref(self) -> Key[Any]:
        """The name of the edited object with its kind. A part gives its owner."""
        return self._key

    def __repr__(self) -> str:
        return f"<{type(self).__module__}.{type(self).__name__} {self._key.name}>"


def _edit_class(kind: str) -> type[Edit]:
    found = class_of(kind)
    edit = getattr(importlib.import_module(found.__module__), f"{found.__name__}Edit", None)
    if edit is None:
        raise TypeError(f"the library cannot change {kind}: use tx.set for a field of it")
    return cast("type[Edit]", edit)


def edit(tx: Transaction, key: Key[Any]) -> Edit:
    """The edit of one object, for ``tx.edit``."""
    return _edit_class(key.kind)(tx, key)


# The classes of one module.


def _clearer(id: str, name: str, owner: str) -> Callable[[Edit], None]:
    def clear(self: Edit) -> None:
        self._tx.clear(self._key, [*self._path, id])

    clear.__name__ = name
    clear.__qualname__ = f"{owner}.{name}"
    clear.__doc__ = f"Gives ``{id}`` its default."
    return clear


def _reader(field: InterfaceField, word: type[Word] | None) -> Callable[[object], Any]:
    match field["shape"]:
        case "list":
            return _list(word if word is not None else _ITEMS[field["items"]])
        case "links":
            return _names
        case shape:
            return word if word is not None else _READ.get(shape, _text)


def _property(field: InterfaceField, word: type[Word] | None) -> _Property[Any]:
    id, doc, shape = field["id"], field["doc"], field["shape"]
    match shape:
        case "link" | "link-or-word":
            return _Target(id, doc, shape == "link-or-word")
        case "links" | "attachments":
            return _Targets(id, doc, field.get("through"), field.get("filter"))
        case "monitors":
            return _Monitors(id, doc)
        case "parts" | "block-map":
            return _Parts(id, doc, field["part"])
        case "block-list":
            return _Blocks(id, doc, field["part"])
        case "block":
            return _Block(id, doc, field["part"])
        case _:
            return _Value(id, doc, _reader(field, word))


def _link_property(field: InterfaceField) -> _Property[Any] | None:
    id, doc = field["id"], field["doc"]
    match field["shape"]:
        case "link" | "link-or-word":
            return _State(id, doc)
        case "links":
            return _States(id, doc, field.get("filter"))
        case "attachments":
            return _Parts(id, f"{doc} Each entry with its settings.", field["part"])
        case _:
            return None


def build(namespace: dict[str, Any], module: str) -> None:
    """Builds the classes of one module of the catalogue into a namespace.

    Each class has properties and empty slots, so an assignment to a misspelt
    field is an error.
    """
    from bigip_control import _native

    where = namespace["__name__"]
    exported: list[str] = []

    def define(name: str, base: type, doc: str, members: dict[str, Any]) -> Any:
        members = {
            "__slots__": (), "__doc__": doc, "__module__": where, "__qualname__": name, **members,
        }
        made = type(name, (base,), members)
        namespace[name] = made
        exported.append(name)
        return made

    for class_name, kind, access, doc, links_name, fields in _native.interface_module(module):
        reads: dict[str, Any] = {"KIND": kind, "ACCESS": access}
        edits: dict[str, Any] = {"KIND": kind}
        links: dict[str, Any] = {}
        for field in fields:
            name, id, shape = field["name"], field["id"], field["shape"]
            word: type[Word] | None = None
            if words := field.get("words"):
                word_name = field["word_class"]
                word = Word(word_name, words, module=where, qualname=word_name)  # type: ignore[call-overload]
                namespace[word_name] = word
                exported.append(word_name)
            reads[name] = _property(field, word)
            if (link := _link_property(field)) is not None:
                links[name] = link
            clear = field.get("clear")
            if access != "manage" or clear is None:
                continue
            if shape in ("parts", "attachments"):
                if field["managed"]:
                    edits[name] = _PartsEditProperty(id, field["doc"], field["part"])
                continue
            edits[name] = _EditProperty(id, field["doc"], _reader(field, word), _writer(field, word))
            edits[clear] = _clearer(id, clear, f"{class_name}Edit")
        if links_name is not None:
            text = f"The state of each link of a ``{kind}``."
            reads["_LINKS"] = define(links_name, ObjectLinks, text, links)
        define(class_name, _BASES.get(kind, Object), doc, reads)
        if access == "manage":
            text = (
                f"The changes to one ``{kind}`` in a transaction. Assign a property to set the "
                "field, and call its ``clear_`` method to give it its default."
            )
            define(f"{class_name}Edit", Edit, text, edits)
    namespace["__all__"] = sorted(exported)


def _names(value: object) -> list[str]:
    return [_text(item) for item in value] if isinstance(value, list) else [_text(value)]
