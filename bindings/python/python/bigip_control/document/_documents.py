# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The base of the generated classes of the documents.

The library reads a document into objects, with the type, the default and the
link of each value. ``build`` makes the class of each block at import, from the
types that the library has. The stub of each module has the types.
"""

from __future__ import annotations

import copy
import json
from collections.abc import Callable, Iterator, Mapping
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone
from functools import cached_property
from types import MappingProxyType
from typing import TYPE_CHECKING, Any, Generic, Literal, TypeAlias, TypeVar, cast

from bigip_control import errors
from bigip_control._protocol import request
from bigip_control.model._kinds import Object, Word
from bigip_control.model.addresses import Network

if TYPE_CHECKING:
    from bigip_control import Key, View
    from bigip_control.errors import BigipError

T = TypeVar("T", bound="DocumentObject")
R_co = TypeVar("R_co", covariant=True)
K_co = TypeVar("K_co", bound=Object, covariant=True)
D_co = TypeVar("D_co", bound="DocumentObject", covariant=True)

JsonValue: TypeAlias = Any
"""A value for which the engine publishes no type."""

_EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)

_ERRORS: dict[str, tuple[type[errors.BigipError], str, str]] = {
    "type": (errors.InvalidError, "invalid", "bigip.document.type"),
    "missing": (errors.InvalidError, "invalid", "bigip.document.missing"),
    "no_object": (errors.NotFoundError, "not-found", "bigip.document.no-object"),
}


@dataclass(frozen=True, slots=True)
class Finding:
    """What does not follow the types. It never has a value of the document."""

    path: str
    """The JSON pointer of the value. It has ``*`` in the place of a name that is a secret."""
    level: Literal["error", "warning"]
    """An ``error`` is a wrong type. A ``warning`` can be correct for another
    version of the engine."""
    rule: str
    """Such as ``type``, ``unknown_property``, ``missing`` or ``limit``."""
    text: str
    """The finding as a sentence."""
    expected: tuple[str, ...] = ()
    """The types that the value can have, for the rule ``type``."""
    property: str | None = None
    """The property, for the rules ``missing`` and ``unknown_class``."""

    def __str__(self) -> str:
        return self.text


def _step(path: str) -> str:
    return path.rpartition("/")[2].replace("~1", "/").replace("~0", "~")


class _Block:
    """The answer of the library for one block."""

    __slots__ = ("given", "id", "native", "others", "parent", "path", "shown", "unknown", "users", "values")

    def __init__(self, reply: dict[str, Any]) -> None:
        self.path: str = reply["path"]
        self.shown: str = reply.get("shown", self.path)
        self.native: str = reply.get("native", self.path)
        self.id: str | None = reply["class"]
        self.parent: str | None = reply["parent"]
        self.values: dict[str, Any] = dict(reply["values"])
        self.given = frozenset(reply["given"])
        self.others: list[tuple[str, Any]] = reply.get("others", [])
        self.unknown: list[str] = reply.get("unknown", [])
        self.users: list[dict[str, str]] = reply.get("used_by", [])


class _Source:
    """The parsed document, with the answer of the library."""

    def __init__(
        self, engine: str, classes: Mapping[str, type[DocumentObject]], text: str, root: str | None
    ) -> None:
        payload = {"engine": engine, "class": root, "objects": True, "document": json.loads(text)}
        reply = request("document_read", payload)
        self.engine = engine
        self.is_whole = root is None
        self.text = text
        self.version: str = reply["version"]
        self.root = reply["root"]
        self.findings = tuple(
            Finding(**{**finding, "expected": tuple(finding.get("expected", ()))})
            for finding in reply["findings"]
        )
        self._classes = classes
        self.blocks = {one["path"]: _Block(one) for one in reply["objects"]}
        self._objects: dict[str, DocumentObject] = {}

    def object(self, path: str) -> DocumentObject:
        """The object of a block. The same block always gives the same object."""
        found = self._objects.get(path)
        if found is None:
            block = self.blocks[path]
            kind = UnknownObject if block.id is None else self._classes[block.id]
            found = self._objects[path] = kind(DocumentNode(self, block))
        return found

    @cached_property
    def json(self) -> Any:
        return json.loads(self.text)

    def json_at(self, path: str) -> Any:
        value = self.json
        for step in path.split("/")[1:]:
            name = step.replace("~1", "/").replace("~0", "~")
            value = value[int(name)] if isinstance(value, list) else value[name]
        return copy.deepcopy(value)

    @cached_property
    def native(self) -> tuple[View, dict[str, list[Key[Any] | BigipError]]]:
        """The view of the native objects of the document, and those of each block."""
        from bigip_control import _native

        if not self.is_whole:
            raise ValueError("a block has native objects only in its whole document")
        return _native.document_natives(self.engine, self.text)

    def native_at(self, block: _Block) -> Iterator[Object]:
        view, blocks = self.native
        for key in blocks.get(block.native, ()):
            if isinstance(key, errors.BigipError):
                raise key
            yield cast(Object, view[key])

    def value(self, value: Any, word: type[Word] | None) -> Any:
        """A value as its type in Python."""
        if isinstance(value, str):
            return value if word is None else word(value)
        if isinstance(value, list):
            return tuple(self.value(one, word) for one in value)
        if not isinstance(value, dict):
            return value
        match value["is"]:
            case "object":
                return self.object(value["path"])
            case "link":
                return self.value(value["to"], None)
            case "device":
                return DeviceLink(value["path"], tuple(value["kinds"]), value.get("address"))
            case "address":
                return Network.parse(value["text"])
            case "time":
                microseconds = value["nanoseconds"] // 1000
                return _EPOCH + timedelta(seconds=value["seconds"], microseconds=microseconds)
            case "secret":
                return self.value(value["value"], word)
            case "map":
                return MappingProxyType({n: self.value(one, word) for n, one in value["entries"]})
            case "json":
                return copy.deepcopy(value["value"])
            case "error":
                kind, category, code = _ERRORS[value["error"]]
                raise kind(errors._local(category, code, value["text"]))
        return None


@dataclass(frozen=True, slots=True)
class DocumentUser:
    """A link that leads to a block."""

    object: DocumentObject
    """The nearest block that has the link."""
    path: str
    """The JSON pointer of the link, such as ``/web/app/service/pool``."""


class DocumentNode:
    """The place of a block in its document. A block has it as ``node``, so that
    the block can have a property of any name."""

    __slots__ = ("_block", "_source")

    def __init__(self, source: _Source, block: _Block) -> None:
        self._source = source
        self._block = block

    @property
    def path(self) -> str:
        """The JSON pointer of the block, such as ``/web/app/pool``."""
        return self._block.path

    @property
    def name(self) -> str:
        """The name that the document gives to the block, such as ``pool``."""
        return _step(self._block.path)

    @property
    def parent(self) -> DocumentObject | None:
        """The block that has this one, or ``None`` for the whole document."""
        parent = self._block.parent
        return None if parent is None else self._source.object(parent)

    @property
    def json(self) -> dict[str, JsonValue]:
        """A copy of the JSON of the block, with its secrets."""
        return cast("dict[str, JsonValue]", self._source.json_at(self._block.path))

    @property
    def used_by(self) -> tuple[DocumentUser, ...]:
        """Each link of the document that leads to the block."""
        users = self._block.users
        return tuple(DocumentUser(self._source.object(u["object"]), u["path"]) for u in users)

    def has(self, property: str) -> bool:
        """Whether the document gives the property, by its name in the document.
        If not, a read gives its default or ``None``."""
        return property in self._block.given

    def __str__(self) -> str:
        return self._block.shown or "the document"

    def __repr__(self) -> str:
        return f"<DocumentNode {self}>"


class DocumentObject:
    """A block of a document.

    A property that is not there gives its default, or ``None``. A link gives its
    object. A read raises an :class:`~bigip_control.errors.InvalidError` for a value
    of a wrong type or a necessary property that is not there, and a
    :class:`~bigip_control.errors.NotFoundError` for a link that leads to nothing.
    """

    __slots__ = ("node",)

    node: DocumentNode
    """The place of the block, its JSON and its users."""

    def __init__(self, node: DocumentNode) -> None:
        if not isinstance(node, DocumentNode):
            raise TypeError("parse gives the objects of a document")
        object.__setattr__(self, "node", node)

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError(f"{name}: a document that parse gives cannot change")

    def __repr__(self) -> str:
        module = type(self).__module__.rpartition(".")[2]
        return f"<{module}.{type(self).__name__} {self.node}>"


class UnknownObject(DocumentObject):
    """A block whose class the types do not have. ``node.json`` has its properties."""

    __slots__ = ()


@dataclass(frozen=True, slots=True)
class DeviceLink(Generic[K_co]):
    """An object of a device that a document names with its path."""

    path: str
    """The full path, such as ``/Common/http``, or the ID of an object that has no path."""
    kinds: tuple[str, ...]
    """The kinds that the object can have. ``ltm/monitor/*`` is each monitor. It
    is empty if the types do not say."""
    address: str | None = None
    """The address in the REST service, if the document names the object with one."""

    def find(self, view: View) -> K_co:
        """The object in a view of the device, without I/O.

        It raises an error if the load did not read a kind that the object can
        have, or if the device does not have the object.
        """
        from bigip_control import _native

        return cast("K_co", _native.view_named(view, list(self.kinds), self.path))

    def __str__(self) -> str:
        return self.path


class Objects(Mapping[str, D_co]):
    """The objects of a block by the names that the document gives."""

    __slots__ = ("_objects",)

    def __init__(self, objects: Mapping[str, D_co]) -> None:
        self._objects = objects

    def of(self, kind: type[T]) -> Objects[T]:
        """The objects of one class, such as ``tenant.objects.of(as3.Application)``."""
        return Objects({n: one for n, one in self._objects.items() if isinstance(one, kind)})

    def __getitem__(self, name: str) -> D_co:
        return self._objects[name]

    def __iter__(self) -> Iterator[str]:
        return iter(self._objects)

    def __len__(self) -> int:
        return len(self._objects)

    def __repr__(self) -> str:
        return f"<Objects {list(self._objects.values())}>"


class Document(Generic[R_co]):
    """A document of an engine that extends BIG-IP, with its objects, its links
    and its check. It cannot change."""

    __slots__ = ("_engine", "_source")

    def __init__(self, engine: str, source: _Source) -> None:
        self._engine = engine
        self._source = source

    @property
    def engine(self) -> str:
        """The engine, such as ``as3``."""
        return self._engine

    @property
    def version(self) -> str:
        """The version of the engine that the types are from."""
        return self._source.version

    @property
    def findings(self) -> tuple[Finding, ...]:
        """What does not follow the types."""
        return self._source.findings

    @property
    def root(self) -> R_co:
        """The object of the whole document, or a tuple of them."""
        return cast("R_co", self._source.value(self._source.root, None))

    @property
    def json(self) -> JsonValue:
        """A copy of the document as the program gave it, with its secrets."""
        return copy.deepcopy(self._source.json)

    def all(self, kind: type[T]) -> list[T]:
        """Each block of one class, at any depth."""
        objects = (self._source.object(path) for path in self._source.blocks)
        return [one for one in objects if isinstance(one, kind)]

    def at(self, pointer: str) -> DocumentObject | None:
        """The block at a JSON pointer, such as ``/web/app/pool``, or ``None``."""
        if pointer and not pointer.startswith("/"):
            raise ValueError("a JSON pointer starts with /")
        return self._source.object(pointer) if pointer in self._source.blocks else None

    def __repr__(self) -> str:
        return f"<Document {self._engine} {self.version}: {len(self._source.blocks)} blocks>"


# The classes of one module.


class _Property:
    # A property with the documentation for help().
    def __init__(self, id: str, doc: str, word: type[Word] | None) -> None:
        self.id = id
        self.__doc__ = doc
        self._word = word

    def __get__(self, obj: DocumentObject | None, owner: type[Any] | None = None) -> Any:
        if obj is None:
            return self
        node = obj.node
        value = node._block.values.get(self.id)
        return None if value is None else node._source.value(value, self._word)

    def __set__(self, obj: DocumentObject, value: object) -> None:
        raise AttributeError(f"{self.id}: a document that parse gives cannot change")


def _objects(self: DocumentObject) -> Objects[DocumentObject]:
    source = self.node._source
    return Objects({name: source.value(one, None) for name, one in self.node._block.others})


def _entries(self: DocumentObject) -> Mapping[str, Any]:
    source = self.node._source
    return MappingProxyType({n: source.value(one, None) for n, one in self.node._block.others})


def _object(self: DocumentObject) -> Object:
    return next(self.node._source.native_at(self.node._block))


def _native_objects(self: DocumentObject) -> tuple[Object, ...]:
    return tuple(self.node._source.native_at(self.node._block))


def _view(self: DocumentObject) -> View:
    return self.node._source.native[0]


_OTHERS: dict[str, tuple[Callable[[Any], object], str]] = {
    "objects": (_objects, "The objects by the names that the document gives."),
    "entries": (_entries, "The values with a name that the document gives."),
}
_NATIVE: dict[str, tuple[Callable[[Any], object], str]] = {
    "object": (_object, "The native object that the block sets, with its types and its links."),
    "native_objects": (_native_objects, "Each native object that the block sets, the main one first."),
    "view": (_view, "The native objects that the document sets, as a view of a device has them."),
}


def build(namespace: dict[str, Any], engine: str) -> None:
    """Builds the classes of the documents of one engine into a namespace."""
    from bigip_control import _native

    where = namespace["__name__"]
    classes: dict[str, type[DocumentObject]] = {}
    exported = ["parse"]
    for described in _native.document_module(engine):
        name, above = described["name"], described["above"]
        members: dict[str, Any] = {
            "__slots__": (), "__doc__": described["doc"], "__module__": where, "__qualname__": name,
        }
        own = [(which, *_NATIVE[which]) for which in described["native"]]
        if (others := described["others"]) is not None:
            own.append((others, *_OTHERS[others]))
        for which, get, doc in own:
            members[which] = property(get, doc=doc)
        for member in described["members"]:
            word: type[Word] | None = None
            if words := member.get("words"):
                word_name = member["word_class"]
                word = namespace.get(word_name)
                if word is None:
                    word = cast(Any, Word)(word_name, words, module=where, qualname=word_name)
                    namespace[word_name] = word
                    exported.append(word_name)
            members[member["name"]] = _Property(member["id"], member["doc"], word)
        base = DocumentObject if above is None else classes[above]
        namespace[name] = classes[described["id"]] = type(name, (base,), members)
        exported.append(name)
    ids = {kind: id for id, kind in classes.items()}

    def parse(document: str | bytes | Mapping[str, Any] | list[Any], kind: Any = None) -> Any:
        """Reads a document, as its JSON text or as the parsed value, and checks it.

        It does no I/O. What does not follow the types is in ``findings``, and is
        no error here. With a class, it reads one object that is not in a whole
        document, such as a reply of the engine.
        """
        root = None
        if kind is not None:
            if kind not in ids:
                raise TypeError(f"{kind!r} is not a class of {where}")
            root = ids[kind].partition(":")[0]
        try:
            text = document if isinstance(document, (str, bytes)) else json.dumps(document)
            text = text.decode() if isinstance(text, bytes) else text
            json.loads(text)
        except (ValueError, TypeError):
            # The error of the parser has the text, which can have a secret.
            text = None
        if text is None:
            record = errors._local("invalid", "bigip.call.argument", "the document is not JSON")
            raise errors.InvalidError(record)
        parsed: Document[Any] = Document(engine, _Source(engine, classes, text, root))
        if kind is not None and not isinstance(parsed.root, kind):
            text = f"the document is not a {kind.__name__}"
            raise errors.InvalidError(errors._local("invalid", "bigip.document.type", text))
        return parsed

    parse.__module__ = where
    parse.__qualname__ = "parse"
    namespace["parse"] = parse
    namespace["__all__"] = sorted(exported)
