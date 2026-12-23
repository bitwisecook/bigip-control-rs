# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The base of the generated classes of the model.

``bigip-control-generate python`` writes one module for each module of the
catalogue, such as :mod:`bigip_control.model.ltm`. Each kind has a class that
reads a loaded :class:`~bigip_control.Observation`, and each kind that the
library can manage also has an edit class that changes it through a
:class:`~bigip_control.Transaction`::

    from bigip_control.model import ltm

    pool = ltm.Pool(view.get(device.key("ltm/pool", "/Common/web")))
    pool.load_balancing_mode                  # str, or None when it is not set

    edit = ltm.PoolEdit(tx, pool.key)
    edit.description = "checkout"
    edit.members["/Common/web1:80"].ratio = 5
    edit.clear_description()

A field gives ``None`` when it is not set or is null. A field that the load did
not read raises :class:`~bigip_control.errors.NotLoadedError`, so an absent
value never looks empty. Every class has typed properties and slots, and no
dynamic attributes.
"""

from __future__ import annotations

import importlib
from collections.abc import Callable, Iterator, Mapping, Sequence
from typing import TYPE_CHECKING, Any, ClassVar, Generic, TypeVar, overload

from bigip_control._native import Key
from bigip_control.errors import NotLoadedError, _Record
from bigip_control.model import addresses

if TYPE_CHECKING:
    from typing_extensions import Self

    import bigip_control
    from bigip_control import Device, FieldState, Key, Transaction

T = TypeVar("T")
O = TypeVar("O", bound="Object")
E = TypeVar("E", bound="Edit")


def _not_loaded(kind: str, field: str, why: str) -> NotLoadedError:
    return NotLoadedError(
        _Record(
            code="bigip.view.not-loaded",
            class_="invalid",
            message=f"{kind} {field}: {why}; load it with device.load or device.extend",
            retry="refresh",
            delivery="not-sent",
            retryable=False,
        )
    )


# Conversions from a value of an observation to the native type of a form.


def _text(value: object) -> str:
    return value if isinstance(value, str) else str(value)


def _integer(value: object) -> int:
    if isinstance(value, bool):
        return int(value)
    return value if isinstance(value, int) else int(str(value))


_TRUE = frozenset(("true", "yes", "enabled", "enable"))


def _flag(value: object) -> bool:
    return value if isinstance(value, bool) else str(value).lower() in _TRUE


def _address(value: object) -> addresses.Address:
    text = _text(value)
    ip, _, domain = text.partition("%")
    return addresses.scoped_address(ip, int(domain) if domain else None)


def _endpoint(value: object) -> addresses.Destination:
    text = _text(value).rsplit("/", 1)[-1]
    # IPv6 uses `.` before the port, and IPv4 uses `:`.
    separator = "." if text.count(":") > 1 else ":"
    host, _, port = text.rpartition(separator)
    ip, _, domain = host.partition("%")
    return addresses.destination(ip, int(port), int(domain) if domain else None)


def _names(value: object) -> list[str]:
    if isinstance(value, list):
        return [_text(item) for item in value]
    return [] if value in ("", "none") else [_text(value)]


class Field(Generic[T]):
    """A field of a generated class: its value, read from the observation."""

    __slots__ = ("id", "_convert")

    def __init__(self, id: str, convert: Callable[[object], T]) -> None:
        self.id = id
        self._convert = convert

    @overload
    def __get__(self, obj: None, owner: type[Any] | None = None) -> Field[T]: ...
    @overload
    def __get__(self, obj: Object, owner: type[Any] | None = None) -> T | None: ...
    def __get__(self, obj: Object | None, owner: type[Any] | None = None) -> Field[T] | T | None:
        if obj is None:
            return self
        state = obj._observation.field(self.id)
        match state.state:
            case "known":
                return self._convert(state.value)
            case "null" | "unset":
                return None
            case "unread":
                raise _not_loaded(obj.KIND, self.id, "the load did not read it")
            case _:
                raise _not_loaded(obj.KIND, self.id, "its value is opaque")

    def __set__(self, obj: Object, value: object) -> None:
        raise AttributeError(f"{self.id} is read-only here: change it through tx.edit")


class PartsField(Generic[O]):
    """The parts of an object, such as the members of a pool, by name."""

    __slots__ = ("id", "_part")

    def __init__(self, id: str, part: type[O] | str) -> None:
        self.id = id
        self._part = part

    def part_class(self, owner: type[Any]) -> type[O]:
        if isinstance(self._part, str):
            # A part kind that is later in the module, or in another module.
            module, _, name = self._part.rpartition(".")
            self._part = getattr(importlib.import_module(module), name)
        return self._part  # type: ignore[return-value]

    @overload
    def __get__(self, obj: None, owner: type[Any] | None = None) -> PartsField[O]: ...
    @overload
    def __get__(self, obj: Object, owner: type[Any] | None = None) -> Mapping[str, O]: ...
    def __get__(
        self, obj: Object | None, owner: type[Any] | None = None
    ) -> PartsField[O] | Mapping[str, O]:
        if obj is None:
            return self
        part = self.part_class(type(obj))
        return {
            name: part(observation)
            for name, observation in obj._observation.parts.items()
            if observation.key.kind == part.KIND
        }

    def __set__(self, obj: Object, value: object) -> None:
        raise AttributeError(f"{self.id} is read-only here: change it through tx.edit")


class Object:
    """An object of one kind, read from an observation of a view."""

    __slots__ = ("_observation",)

    KIND: ClassVar[str] = ""
    """The kind, such as ``ltm/pool``."""
    ACCESS: ClassVar[str] = "refer"
    """``manage``, ``read`` or ``refer``."""

    def __init__(self, observation: bigip_control.Observation) -> None:
        if observation.key.kind != self.KIND:
            raise TypeError(f"{type(self).__name__} reads {self.KIND}, not {observation.key.kind}")
        self._observation = observation

    @classmethod
    def key_of(cls, device: Device, path: str) -> Key:
        """The key of the object of this kind at ``path``."""
        return device.key(cls.KIND, path)

    @classmethod
    def all_in(cls, view: bigip_control.View) -> dict[str, Self]:
        """Each object of this kind in the view, by its full path."""
        found: dict[str, Self] = {}
        for key in view.keys():
            if key.kind == cls.KIND and key.name is not None:
                observation = view.get(key)
                if observation is not None:
                    found[key.name] = cls(observation)
        return found

    @property
    def key(self) -> Key:
        return self._observation.key

    @property
    def name(self) -> str | None:
        """The full path, such as ``/Common/web``."""
        return self._observation.key.name

    @property
    def observation(self) -> bigip_control.Observation:
        return self._observation

    def field_state(self, field: str) -> FieldState:
        """The state of a field by its catalogue name, such as ``default-pool``."""
        return self._observation.field(field)

    def __eq__(self, other: object) -> bool:
        return type(other) is type(self) and other._observation.key == self._observation.key  # type: ignore[attr-defined]

    def __hash__(self) -> int:
        return hash((type(self), self._observation.key))

    def __repr__(self) -> str:
        return f"<{type(self).__module__}.{type(self).__name__} {self.name}>"


# Edits.


def _native(value: object, id: str = "", to: Sequence[str] = ()) -> object:
    """The value that a transaction takes. An object must have a kind that the field can name."""
    if isinstance(value, Object | Key):
        kind = value.KIND if isinstance(value, Object) else value.kind
        if to and kind not in to:
            raise TypeError(f"{id} takes {' or '.join(to)}, not {kind}")
        return value.name
    if isinstance(value, bool | int | str):
        return value
    if isinstance(value, Sequence):
        return [_native(item, id, to) for item in value]
    # An address or a destination of `addresses` gives the BIG-IP text.
    return str(value)


class EditField(Generic[T]):
    """A field of an edit class: an assignment sets the value in the transaction."""

    __slots__ = ("id", "to")

    def __init__(self, id: str, to: Sequence[str] = ()) -> None:
        self.id = id
        self.to = to

    @overload
    def __get__(self, obj: None, owner: type[Any] | None = None) -> EditField[T]: ...
    @overload
    def __get__(self, obj: Edit, owner: type[Any] | None = None) -> T | None: ...
    def __get__(self, obj: Edit | None, owner: type[Any] | None = None) -> EditField[T] | T | None:
        if obj is None:
            return self
        raise AttributeError(f"{self.id}: an edit holds only changes; read the field from the view")

    def __set__(self, obj: Edit, value: T) -> None:
        if value is None:
            raise TypeError(f"None cannot set {self.id}: call clear_ for the field")
        obj._set(self.id, _native(value, self.id, self.to))


class PartsEdit(Generic[E]):
    """The parts of an edited object, by name."""

    __slots__ = ("_owner", "_id", "_part")

    def __init__(self, owner: Edit, id: str, part: type[E]) -> None:
        self._owner = owner
        self._id = id
        self._part = part

    def __getitem__(self, name: str) -> E:
        return self._part(self._owner._tx, self._owner._key, (*self._owner._path, self._id, name))

    def __delitem__(self, name: str) -> None:
        """Removes one part, and leaves the others."""
        self._owner._tx.delete(self._owner._key.part(self._part.KIND, name))


class PartsEditField(Generic[E]):
    __slots__ = ("id", "_part")

    def __init__(self, id: str, part: type[E] | str) -> None:
        self.id = id
        self._part = part

    @overload
    def __get__(self, obj: None, owner: type[Any] | None = None) -> PartsEditField[E]: ...
    @overload
    def __get__(self, obj: Edit, owner: type[Any] | None = None) -> PartsEdit[E]: ...
    def __get__(
        self, obj: Edit | None, owner: type[Any] | None = None
    ) -> PartsEditField[E] | PartsEdit[E]:
        if obj is None:
            return self
        if isinstance(self._part, str):
            module, _, name = self._part.rpartition(".")
            self._part = getattr(importlib.import_module(module), name)
        return PartsEdit(obj, self.id, self._part)  # type: ignore[arg-type]


class Edit:
    """The changes to one object, held in a transaction."""

    __slots__ = ("_tx", "_key", "_path")

    KIND: ClassVar[str] = ""

    def __init__(self, tx: Transaction, key: Key, path: tuple[str, ...] = ()) -> None:
        if not path and key.kind != self.KIND:
            raise TypeError(f"{type(self).__name__} edits {self.KIND}, not {key.kind}")
        self._tx = tx
        self._key = key
        self._path = path

    @property
    def key(self) -> Key:
        return self._key

    def _set(self, field: str, value: object) -> None:
        self._tx.set(self._key, [*self._path, field], value)  # type: ignore[arg-type]

    def _clear(self, field: str) -> None:
        self._tx.clear(self._key, [*self._path, field])

    def __repr__(self) -> str:
        return f"<{type(self).__module__}.{type(self).__name__} {self._key.name}>"


_READ: dict[str, Callable[[object], object]] = {
    "integer": _integer,
    "flag": _flag,
    "address": _address,
    "endpoint": _endpoint,
    "links": _names,
}
"""The conversion of each form that is not text."""


def _clearer(id: str, name: str, owner: str) -> Callable[[Edit], None]:
    def clear(self: Edit) -> None:
        self._clear(id)

    clear.__name__ = name
    clear.__qualname__ = f"{owner}.{name}"
    clear.__doc__ = f"Clears ``{id}``."
    return clear


def build(namespace: dict[str, Any], module: str) -> None:
    """Builds the classes of one module of the catalogue into a namespace.

    Each class has typed descriptors and empty slots, so an assignment to a
    misspelt field is an error.
    """
    from bigip_control import _native

    exported: list[str] = []
    where = namespace["__name__"]
    for class_name, kind, access, doc, fields in _native.interface_module(module):
        reads: dict[str, Any] = {
            "__slots__": (),
            "__doc__": doc,
            "__module__": where,
            "__qualname__": class_name,
            "KIND": kind,
            "ACCESS": access,
        }
        edits: dict[str, Any] = {
            "__slots__": (),
            "__doc__": f"The changes to one ``{kind}`` in a transaction. Assign a field to set "
            "it, and call its ``clear_`` method to clear it.",
            "__module__": where,
            "__qualname__": f"{class_name}Edit",
            "KIND": kind,
        }
        for name, id, form, part, part_edit, editable, clear, _, to in fields:
            if form == "parts":
                reads[name] = PartsField(id, part)
                if editable and part_edit is not None:
                    edits[name] = PartsEditField(id, part_edit)
                continue
            reads[name] = Field(id, _READ.get(form, _text))
            if editable:
                edits[name] = EditField(id, to)
                edits[clear] = _clearer(id, clear, f"{class_name}Edit")
        namespace[class_name] = type(class_name, (Object,), reads)
        exported.append(class_name)
        if access == "manage":
            namespace[f"{class_name}Edit"] = type(f"{class_name}Edit", (Edit,), edits)
            exported.append(f"{class_name}Edit")
    namespace["__all__"] = sorted(exported)


def kinds_of(module: object) -> Iterator[type[Object]]:
    """Each generated class of a module."""
    for value in vars(module).values():
        if isinstance(value, type) and issubclass(value, Object) and value.KIND:
            yield value
