# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Linked BIG-IP objects.

A :class:`View` holds what one load returned and never changes. A
:class:`Draft` holds changes to one view. Links lead to objects and not to
names, so renaming an object once renames it for everything that uses it.
"""

from __future__ import annotations

import json
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, field
from enum import Enum
from functools import cached_property
from ipaddress import IPv4Address, IPv6Address
from typing import TYPE_CHECKING, Any, ClassVar, Generic, TypeVar, Union, cast, overload

from . import addresses, drivers
from ._native import NativeDriverError, ObjectDraft, ObjectView
from .model import ObjectPath

if TYPE_CHECKING:
    from .ltm import Ltm

T = TypeVar("T")
ObjectT = TypeVar("ObjectT", bound="BigipObject")
Record = dict[str, Any]


class Reason(str, Enum):
    """Why a link does not lead to an object."""

    NOT_CONFIGURED = "not_configured"
    NOT_FOUND = "not_found"
    NOT_LOADED = "not_loaded"


@dataclass(frozen=True)
class ObjectRef:
    """An object's kind, name and parent. It outlives any view."""

    kind: str
    name: str | None = None
    parent: ObjectRef | None = None

    def __str__(self) -> str:
        kind = self.kind
        if self.parent is not None:
            # ltm pool /Common/web members /Common/web1:80
            kind = f"{self.parent} {kind.removeprefix(self.parent.kind).lstrip()}"
        if self.name is None:
            return kind
        return f'{kind} "{self.name}"' if " " in self.name else f"{kind} {self.name}"


class LinkError(LookupError):
    """A link or a name that does not lead to an object."""

    def __init__(self, object: ObjectRef | None, field: str, target: str | None, reason: Reason):
        self.object = object
        self.field = field
        self.target = target
        self.reason = reason
        start = field if object is None else f"{object} {field}"
        arrow = "" if target is None else f" -> {target}"
        super().__init__(f"{start}{arrow}: {reason.value.replace('_', ' ')}")

    def __str__(self) -> str:
        return cast(str, self.args[0])


class ObjectNotFoundError(LinkError, KeyError):
    """No object with this name is in the view or collection."""


class NotRecognisedError(ValueError):
    """A field holds something that its type does not cover."""


class EditError(ValueError):
    """A draft did not accept a change. The draft is as it was before."""


class PlanBlockedError(RuntimeError):
    """No safe order of steps exists.

    ``reason`` is ``still_named``, ``not_proved``, ``cannot_coexist``,
    ``needs_temporary_name``, ``values_in_loop`` or ``only_at_creation``, and ``objects`` are the ones in
    the way. For ``still_named``, they have text with the old name of an object.
    Change it, then call :meth:`Draft.reviewed` for each.
    """

    def __init__(self, message: str, reason: str, objects: tuple[ObjectRef, ...]) -> None:
        super().__init__(message)
        self.reason = reason
        self.objects = objects


@dataclass(frozen=True)
class Use:
    """One use of an object."""

    object: BigipObject
    field: str
    in_text: bool
    """The name was found in code, or in a field that is not described."""


class Uses(Sequence[Use]):
    """Everything that uses an object."""

    def __init__(self, uses: Sequence[Use], complete: bool) -> None:
        self._uses = uses
        self.complete = complete
        """Whether everything that could use it was read. If not, an empty list
        does not prove that it is unused."""

    @overload
    def __getitem__(self, index: int) -> Use: ...
    @overload
    def __getitem__(self, index: slice) -> Sequence[Use]: ...
    def __getitem__(self, index: int | slice) -> Use | Sequence[Use]:
        return self._uses[index]

    def __len__(self) -> int:
        return len(self._uses)


class _Source:
    """A view or a draft: objects by position. Positions are never shown."""

    def _record(self, at: int) -> Record:
        raise NotImplementedError

    def _positions(self) -> Iterable[int]:
        raise NotImplementedError

    def _parts(self, at: int) -> Iterable[int]:
        raise NotImplementedError

    def _users(self, at: int) -> Uses:
        raise NotImplementedError

    def _proves(self, kind: str) -> bool:
        raise NotImplementedError

    def _object(self, at: int) -> BigipObject:
        return _CLASSES.get(self._record(at)["kind"], BigipObject)(self, at)

    def _reference(self, at: int) -> ObjectRef:
        record = self._record(at)
        parent = record.get("parent")
        owner = None if parent is None else self._reference(parent)
        return ObjectRef(record["kind"], record["name"], owner)

    def _of_class(self, kind: type[ObjectT]) -> Objects[ObjectT]:
        found = (at for at in self._positions() if self._record(at)["kind"] == kind._kind)
        return Objects(self, kind, found)

    @property
    def ltm(self) -> Ltm:
        """Local traffic objects."""
        from .ltm import Ltm

        return Ltm(self)

    def __iter__(self) -> Iterator[BigipObject]:
        return map(self._object, self._positions())


class View(_Source):
    """The objects that one load returned. It never changes."""

    def __init__(self, native: ObjectView) -> None:
        self._native = native
        message = json.loads(native.describe())
        self._records: list[Record] = message["objects"]
        self._proved = frozenset(message["proved"])
        self.authority: str = message["authority"]
        self.complete: bool = message["coverage"] is None
        """Whether the whole configuration was read."""

    @classmethod
    def load(
        cls,
        driver: drivers.Driver,
        kind: str,
        *,
        authority: str = "default",
        follow: Iterable[str] = (),
        whole: bool = False,
    ) -> View:
        """Read every object of a kind, and everything on the ``follow`` paths.

        ``whole`` says that the account, or a text file, covers every partition of
        the whole configuration. Only then can an object be *not found*, or be
        deleted safely. A UCS archive always covers everything. A live device
        never proves that an object is unused, because not every kind is read.
        """
        from .estate import _driver

        if isinstance(follow, str):
            raise TypeError("follow must be an iterable of paths")
        request = {
            "driver": _driver(driver),
            "authority": authority,
            "kind": kind,
            "follow": [path.replace("_", "-") for path in follow],
            "whole": whole,
        }
        try:
            return cls(ObjectView.load(json.dumps(request)))
        except NativeDriverError as error:
            from .adaptor import DriverError

            raise DriverError(*error.args) from error

    def draft(self) -> Draft:
        """Start making changes."""
        return Draft(self)

    def get(self, ref: ObjectRef) -> BigipObject | None:
        """Find an object, such as one from an earlier view."""
        at = self._index.get(ref)
        return None if at is None else self._object(at)

    def __getitem__(self, ref: ObjectRef) -> BigipObject:
        found = self.get(ref)
        if found is None:
            raise _not_found(self, ref.kind, ref.name)
        return found

    def __contains__(self, item: object) -> bool:
        if isinstance(item, BigipObject):
            return item._source is self
        return item in self._index

    def __len__(self) -> int:
        return len(self._records)

    def __repr__(self) -> str:
        return f"<view of {self.authority}: {len(self)} objects>"

    @cached_property
    def _index(self) -> dict[ObjectRef, int]:
        return {self._reference(at): at for at in self._positions()}

    @cached_property
    def _parts_of(self) -> dict[int, list[int]]:
        parts: dict[int, list[int]] = {}
        for at, record in enumerate(self._records):
            if (owner := record.get("parent")) is not None:
                parts.setdefault(owner, []).append(at)
        return parts

    @cached_property
    def _users_of(self) -> dict[int, list[tuple[int, str, bool]]]:
        return _users_of(self)

    def _record(self, at: int) -> Record:
        return self._records[at]

    def _positions(self) -> Iterable[int]:
        return range(len(self._records))

    def _parts(self, at: int) -> Iterable[int]:
        return self._parts_of.get(at, ())

    def _users(self, at: int) -> Uses:
        complete = self._records[at].get("users_known", False)
        return _uses(self, self._users_of.get(at, ()), complete)

    def _proves(self, kind: str) -> bool:
        return kind in self._proved


def _users_of(source: _Source) -> dict[int, list[tuple[int, str, bool]]]:
    users: dict[int, list[tuple[int, str, bool]]] = {}
    for at in source._positions():
        for link in source._record(at).get("links", ()):
            if (to := link.get("to")) is not None:
                use = (at, link["field"], link.get("in_text", False))
                users.setdefault(to, []).append(use)
    return users


def _uses(source: _Source, users: Iterable[tuple[int, str, bool]], complete: bool) -> Uses:
    found = [Use(source._object(at), _python(name), text) for at, name, text in users]
    return Uses(found, complete)


def _python(field: str) -> str:
    return field.replace("-", "_")


def _not_found(source: _Source, kind: str, name: str | None) -> ObjectNotFoundError:
    reason = Reason.NOT_FOUND if source._proves(kind) else Reason.NOT_LOADED
    return ObjectNotFoundError(None, kind, name, reason)


_CLASSES: dict[str, type[BigipObject]] = {}


class BigipObject:
    """One object in a view or a draft.

    It is only a position, so two objects are equal if they are the same object
    in the same view. Use :attr:`ref` to find it in another view.
    """

    # With slots and no dictionary, setting a misspelt field is an error.
    __slots__ = ("_at", "_source")
    __match_args__: ClassVar[tuple[str, ...]] = ("name",)

    _kind: ClassVar[str] = ""

    def __init_subclass__(cls, *, kind: str) -> None:
        cls._kind = kind
        _CLASSES[kind] = cls

    def __init__(self, source: _Source, at: int) -> None:
        self._source = source
        self._at = at

    _source: _Source
    _at: int

    @property
    def _record(self) -> Record:
        return self._source._record(self._at)

    @property
    def kind(self) -> str:
        """What it is, such as ``ltm pool``."""
        return cast(str, self._record["kind"])

    @property
    def name(self) -> str | None:
        """The full name, or None for an object that has none."""
        name = self._record["name"]
        try:
            return ObjectPath(name) if name is not None else None
        except ValueError:
            return cast(str, name)

    @property
    def ref(self) -> ObjectRef:
        """Its kind, name and parent, for use as a key or in another view."""
        return self._source._reference(self._at)

    @property
    def parent(self) -> BigipObject | None:
        """The object that it is part of."""
        owner = self._record.get("parent")
        return None if owner is None else self._source._object(owner)

    @property
    def used_by(self) -> Uses:
        """Everything that uses it."""
        return self._source._users(self._at)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, BigipObject):
            return NotImplemented
        return self._source is other._source and self._at == other._at

    def __hash__(self) -> int:
        return hash(self._at)

    def __str__(self) -> str:
        return str(self.ref)

    def __repr__(self) -> str:
        return f"<{self.ref}>"


def _edit(target: BigipObject, change: str, **details: object) -> None:
    """Make one change to an object that a draft opened."""
    source = target._source
    if not isinstance(source, Draft):
        raise AttributeError(f"{target} is in a view. Change draft.edit({target!r}) instead")
    source._apply(change, object=target._at, **details)


class _Field(Generic[T]):
    """One field of a kind. Its name in the catalogue has hyphens."""

    def __init__(self, field: str | None = None) -> None:
        self.field = field or ""

    def __set_name__(self, owner: type, name: str) -> None:
        self.name = name
        self.field = self.field or name.replace("_", "-")

    @overload
    def __get__(self, target: None, owner: type) -> _Field[T]: ...
    @overload
    def __get__(self, target: BigipObject, owner: type) -> T: ...
    def __get__(self, target: BigipObject | None, owner: type) -> _Field[T] | T:
        return self if target is None else self.read(target)

    def read(self, target: BigipObject) -> T:
        raise NotImplementedError


class Value(_Field[T]):
    """A field that is not a link."""

    def __init__(
        self, native: Callable[[Any], T | None], *, required: bool = False, fixed: bool = False
    ) -> None:
        super().__init__()
        self.native = native
        self.required = required
        self.fixed = fixed

    def read(self, target: BigipObject) -> T:
        record = target._record
        stored = record.get("values", {}).get(self.field, record.get(self.field))
        if stored is None:
            if self.required:
                raise LinkError(target.ref, self.name, None, Reason.NOT_CONFIGURED)
            return cast(T, None)
        value = self.native(stored)
        if value is None:
            raise NotRecognisedError(f"{target} {self.name} is not recognised: {stored!r}")
        return value

    def __set__(self, target: BigipObject, value: object) -> None:
        if self.fixed:
            raise AttributeError(f"{self.name} cannot be changed")
        if value is None:
            _edit(target, "clear", field=self.field)
        else:
            _edit(target, "set", field=self.field, value=_message(value))


def _message(value: object) -> object:
    """A native value as the Rust side reads it."""
    if isinstance(value, tuple) and len(value) == 2:
        value = addresses.destination(*value)
    if isinstance(value, (IPv4Address, IPv6Address)):
        parts: Record = {"ip": str(getattr(value, "ip", value))}
        for part in ("route_domain", "port"):
            if (number := getattr(value, part, None)) is not None:
                parts[part] = int(number)
        return parts
    if isinstance(value, (bool, int, str)):
        return value
    raise TypeError(f"a field cannot hold {value!r}")


def text(stored: Any) -> str | None:
    """Any text."""
    return stored if isinstance(stored, str) else str(stored)


def number(stored: Any) -> int | None:
    """A whole number."""
    return stored if type(stored) is int else None


def flag(stored: Any) -> bool | None:
    """On or off."""
    return stored if isinstance(stored, bool) else None


def address(stored: Any) -> addresses.Address | None:
    """An address with no port."""
    if not isinstance(stored, dict) or "port" in stored:
        return None
    return addresses.scoped_address(stored["ip"], stored.get("route_domain"))


def destination(stored: Any) -> addresses.Destination | None:
    """An address and a port."""
    if not isinstance(stored, dict) or "port" not in stored:
        return None
    return addresses.destination(stored["ip"], stored["port"], stored.get("route_domain"))


def _stored_links(target: BigipObject, field: str) -> list[Record]:
    links = target._record.get("links", ())
    return [link for link in links if link["field"] == field and not link.get("in_text")]


def _follow(target: BigipObject, name: str, link: Record) -> BigipObject:
    if (to := link.get("to")) is None:
        raise LinkError(target.ref, name, link["name"], Reason(link["reason"]))
    return target._source._object(to)


class Link(_Field[ObjectT]):
    """A field that leads to one object."""

    def read(self, target: BigipObject) -> ObjectT:
        for link in _stored_links(target, self.field):
            return cast(ObjectT, _follow(target, self.name, link))
        raise LinkError(target.ref, self.name, None, Reason.NOT_CONFIGURED)

    def __set__(self, target: BigipObject, value: ObjectT | None) -> None:
        _set_links(target, self.field, () if value is None else (value,))


class LinkList(_Field[tuple[ObjectT, ...]]):
    """A field that leads to several objects, in order."""

    def read(self, target: BigipObject) -> tuple[ObjectT, ...]:
        links = _stored_links(target, self.field)
        return tuple(cast(ObjectT, _follow(target, self.name, link)) for link in links)

    def __set__(self, target: BigipObject, value: Iterable[ObjectT] | None) -> None:
        _set_links(target, self.field, tuple(value or ()))


def _set_links(target: BigipObject, field: str, objects: tuple[BigipObject, ...]) -> None:
    source = target._source
    if not objects or not isinstance(source, Draft):
        _edit(target, "clear", field=field)
        return
    positions = [source._own(linked) for linked in objects]
    _edit(target, "link", field=field, targets=positions)


@dataclass(frozen=True)
class LinkState(Generic[ObjectT]):
    """One link as configured."""

    _target: BigipObject = field(repr=False)
    _link: Record = field(repr=False, compare=False)
    field: str
    path: str | None
    """The full name that it leads to, or None if it is not set."""
    reason: Reason | None
    """Why it cannot be followed, or None if it can."""

    def get(self) -> ObjectT:
        """Follow it."""
        if self.reason is Reason.NOT_CONFIGURED:
            raise LinkError(self._target.ref, self.field, None, self.reason)
        return cast(ObjectT, _follow(self._target, self.field, self._link))

    def optional(self) -> ObjectT | None:
        """Follow it, or give None if it is not set. It still fails if the object
        was not found or not loaded."""
        return None if self.reason is Reason.NOT_CONFIGURED else self.get()


class Links:
    """The links of one object as they are configured. Reading them never fails.

    Each kind with links has a subclass with one property for each of them.
    """

    __slots__ = ("_target",)

    def __init__(self, target: BigipObject) -> None:
        self._target = target

    def _all(self, link: _Field[tuple[ObjectT, ...]]) -> tuple[LinkState[ObjectT], ...]:
        return tuple(self._states(link))

    def _one(self, link: _Field[ObjectT]) -> LinkState[ObjectT]:
        for state in self._states(link):
            return state
        return LinkState(self._target, {}, link.name, None, Reason.NOT_CONFIGURED)

    def _states(self, known: _Field[Any]) -> Iterator[LinkState[Any]]:
        for link in _stored_links(self._target, known.field):
            to = link.get("to")
            path = link["name"] if to is None else self._target._source._record(to)["name"]
            reason = None if to is not None else Reason(link["reason"])
            yield LinkState(self._target, link, known.name, path, reason)


class Objects(Mapping[str, ObjectT]):
    """Objects of one kind, by full name. A number gives one by its place."""

    def __init__(self, source: _Source, kind: type[ObjectT], positions: Iterable[int]) -> None:
        self._source = source
        self._kind = kind
        self._places = tuple(positions)

    @cached_property
    def _names(self) -> dict[str, int]:
        return {self._source._record(at)["name"]: at for at in self._places}

    def __getitem__(self, key: str | int) -> ObjectT:
        if isinstance(key, int):
            at = self._places[key]
        elif (found := self._names.get(key)) is not None:
            at = found
        else:
            raise _not_found(self._source, self._kind._kind, key)
        return self._kind(self._source, at)

    def __iter__(self) -> Iterator[str]:
        return iter(self._names)

    def __len__(self) -> int:
        return len(self._places)

    def __repr__(self) -> str:
        return f"<{len(self)} of {self._kind._kind}>"


class Parts(Objects[ObjectT]):
    """Objects that are part of one owner, such as a pool's members."""

    def __init__(self, owner: BigipObject, kind: type[ObjectT]) -> None:
        source = owner._source
        parts = (at for at in source._parts(owner._at) if source._record(at)["kind"] == kind._kind)
        super().__init__(source, kind, parts)
        self._owner = owner

    def __delitem__(self, key: str | int) -> None:
        _edit(self[key], "delete")


@dataclass(frozen=True)
class User:
    """One use of an object, as plain values."""

    object: ObjectRef
    field: str


@dataclass(frozen=True)
class Refusal:
    """One reason why the result of a draft would not be valid."""

    reason: str
    object: ObjectRef
    message: str
    users: tuple[User, ...] = ()
    other: ObjectRef | None = None

    def __str__(self) -> str:
        return self.message


@dataclass(frozen=True)
class Setting:
    """What a field becomes. With no value and no links, it is cleared."""

    value: object = None
    links: tuple[ObjectRef, ...] = ()


@dataclass(frozen=True)
class Create:
    """Create an object, perhaps as a copy of another with some changes."""

    object: ObjectRef
    copy_of: ObjectRef | None = None
    settings: Mapping[str, Setting] = field(default_factory=dict)


@dataclass(frozen=True)
class Move:
    """Rename an object in place."""

    object: ObjectRef
    to: ObjectRef


@dataclass(frozen=True)
class Change:
    """Change some fields of an object."""

    object: ObjectRef
    settings: Mapping[str, Setting]


@dataclass(frozen=True)
class Delete:
    """Delete an object and its parts."""

    object: ObjectRef


Step = Union[Create, Move, Change, Delete]


@dataclass(frozen=True)
class Review:
    """Code that uses a name which is about to change. Nothing rewrites it."""

    user: ObjectRef
    old: ObjectRef
    new: ObjectRef


@dataclass(frozen=True)
class Plan:
    """Steps in a safe order, and code that a person has to look at first."""

    review: tuple[Review, ...]
    steps: tuple[Step, ...]


class Draft(_Source):
    """Changes to one view. Reading it gives what the changes would leave."""

    def __init__(self, view: View) -> None:
        self.view = view
        self._native: ObjectDraft = view._native.draft()
        self._added = 0

    def edit(self, target: ObjectT) -> ObjectT:
        """Open an object to change its fields."""
        return type(target)(self, self._own(target))

    def rename(self, target: BigipObject, name: str) -> None:
        """Change an object's name, for everything that uses it."""
        self._apply("rename", object=self._own(target), name=str(name))

    def move_folder(self, folder: str, to: str) -> None:
        """Rename everything in a folder."""
        self._apply("move_folder", **{"from": str(folder), "to": str(to)})

    def delete(self, target: BigipObject) -> None:
        """Delete an object and its parts."""
        self._apply("delete", object=self._own(target))

    def add(self, kind: type[ObjectT], name: str, **fields: object) -> ObjectT:
        """Add an object, and set some of its fields."""
        return self._add(kind, fields, "add", kind=kind._kind, name=str(name))

    def reviewed(self, target: BigipObject) -> None:
        """Record that a person checked the names in an object's code."""
        self._apply("reviewed", object=self._own(target))

    def check(self) -> tuple[Refusal, ...]:
        """Every reason why the result would not be valid. Empty if it is."""
        return tuple(map(_refusal, self._state["refusals"]))

    def plan(self, *, move: Iterable[str] = (), temporary: str | None = None) -> Plan:
        """Work out a safe order for the changes.

        ``move`` lists the kinds that can be renamed in place. Other objects are
        copied, their users pointed at the copy, and the original deleted.
        ``temporary`` is added to a name when names change places.

        Raises :class:`PlanBlockedError` if there is no safe order.
        """
        allowed = {"move": list(move), "temporary": temporary}
        return _plan(json.loads(self._native.plan(json.dumps(allowed))))

    def _own(self, target: BigipObject) -> int:
        if not isinstance(target, BigipObject):
            raise TypeError(f"expected a BIG-IP object, not {target!r}")
        if target._source is not self and target._source is not self.view:
            raise EditError(f"{target} is from another view. Find it with view.get(object.ref)")
        return target._at

    def _apply(self, change: str, **details: object) -> None:
        try:
            self._native.apply(json.dumps({"edit": change, **details}))
        except NativeDriverError as error:
            raise EditError(error.args[0]) from None
        self.__dict__.pop("_state", None)
        self.__dict__.pop("_users_of", None)

    def _add(
        self, made: type[ObjectT], fields: Mapping[str, object], change: str, /, **details: object
    ) -> ObjectT:
        self._apply(change, **details)
        added = made(self, len(self.view) + self._added)
        self._added += 1
        for name, value in fields.items():
            setattr(added, name, value)
        return added

    @cached_property
    def _state(self) -> Record:
        state: Record = json.loads(self._native.state())
        state["changed"] = {int(at): record for at, record in state["changed"].items()}
        state["removed"] = frozenset(state["removed"])
        return state

    @cached_property
    def _users_of(self) -> dict[int, list[tuple[int, str, bool]]]:
        return _users_of(self)

    def _record(self, at: int) -> Record:
        if at in self._state["removed"]:
            raise EditError("the object was deleted in this draft")
        return self._state["changed"].get(at) or self.view._record(at)

    def _positions(self) -> Iterable[int]:
        every = range(len(self.view) + self._added)
        return (at for at in every if at not in self._state["removed"])

    def _parts(self, at: int) -> Iterable[int]:
        removed = self._state["removed"]
        yield from (part for part in self.view._parts(at) if part not in removed)
        for part, record in self._state["changed"].items():
            if part >= len(self.view) and record.get("parent") == at:
                yield part

    def _users(self, at: int) -> Uses:
        # Only this draft can use an object that it added.
        old = at < len(self.view)
        complete = not old or self.view._record(at).get("users_known", False)
        return _uses(self, self._users_of.get(at, ()), complete)

    def _proves(self, kind: str) -> bool:
        return self.view._proves(kind)


def _ref(message: Record) -> ObjectRef:
    parent = message["parent"]
    return ObjectRef(message["kind"], message["name"], _ref(parent) if parent else None)


def _refusal(message: Record) -> Refusal:
    other = message.get("other")
    return Refusal(
        message["reason"],
        _ref(message["object"]),
        message["message"],
        tuple(User(_ref(u["object"]), _python(u["field"])) for u in message.get("users", ())),
        _ref(other) if other else None,
    )


def _settings(message: Record) -> dict[str, Setting]:
    def setting(stored: Record) -> Setting:
        value = stored.get("value")
        native = address(value) or destination(value) or value
        return Setting(native, tuple(map(_ref, stored.get("links", ()))))

    return {_python(name): setting(stored) for name, stored in message.items()}


def _step(message: Record) -> Step:
    target = _ref(message["object"])
    action = message["action"]
    if action == "create":
        source = message["copy_of"]
        return Create(target, _ref(source) if source else None, _settings(message["settings"]))
    if action == "move":
        return Move(target, _ref(message["to"]))
    if action == "change":
        return Change(target, _settings(message["settings"]))
    return Delete(target)


def _plan(message: Record) -> Plan:
    if blocked := message.get("blocked"):
        objects = tuple(map(_ref, blocked["objects"]))
        raise PlanBlockedError(blocked["message"], blocked["reason"], objects)
    review = (Review(_ref(r["user"]), _ref(r["old"]), _ref(r["new"])) for r in message["review"])
    return Plan(tuple(review), tuple(map(_step, message["steps"])))
