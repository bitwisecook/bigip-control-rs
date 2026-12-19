# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Tokens for secrets, and the resolvers that get their values.

A transaction has a :class:`SecretToken` in place of each secret. The providers have the
:class:`SecretResolver`, and only the driver gets the value, immediately before it sends the
change::

    providers = Providers.in_memory().secrets(EnvSecretResolver())
    adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver))}, providers=providers)
    device = adaptor.device("east-a")
    tx = device.transaction()
    # The value is in the environment variable CHECKOUT_PROBE.
    tx.secret(device.key("ltm/monitor/http", "/Common/probe"), ["password"], SecretToken("checkout-probe"))
    tx.load()
    tx.commit()

For a store such as Vault, write a resolver with the client of that store::

    class VaultSecretResolver:
        def __init__(self, client):
            self.client = client

        def resolve(self, lookup):
            path, _, field = lookup.location.partition("#")
            found = self.client.secrets.kv.v2.read_secret_version(
                path, version=lookup.version, raise_on_deleted_version=True)
            return found["data"]["data"].get(field)

An agent that serves more than one application also has a :class:`SecretAgent`, which adds
a map of names and permissions in front of its resolvers.
"""

from __future__ import annotations

import os
import re
import sys
from collections.abc import Callable, Iterable, Mapping
import errno as _errno
from dataclasses import dataclass, field, replace
from enum import Enum
from types import TracebackType
from typing import Any, Protocol, Union

from bigip_control import errors as _errors


class SecretReason(str, Enum):
    """Why a secret is not available, or why it is not on the device."""

    #: The map has no secret with this name.
    UNKNOWN_SECRET = "unknown_secret"
    #: The map has no source with this name.
    UNKNOWN_SOURCE = "unknown_source"
    #: The source does not permit this application to use this location.
    NOT_ALLOWED = "not_allowed"
    #: The location has an empty, ``.`` or ``..`` part.
    INVALID_LOCATION = "invalid_location"
    #: The token has text that is not permitted.
    INVALID_TOKEN = "invalid_token"
    #: The driver has no resolver, or the agent has none for the kind of the source.
    NO_RESOLVER = "no_resolver"
    #: The resolver does not have the secret.
    NOT_FOUND = "not_found"
    #: The resolver raised an exception, which is ``__cause__``.
    RESOLVER_FAILED = "resolver_failed"
    #: The value is empty, or starts with ``$M$``. BIG-IP reads the first as no password
    #: and the second as a value that it encrypted.
    INVALID_VALUE = "invalid_value"
    #: The driver did not send the change, for example because the object does not exist.
    NOT_WRITTEN = "not_written"
    #: The device refused the change.
    REFUSED = "refused"
    #: The device possibly has the value. Read the object before you write again.
    UNCERTAIN = "uncertain"
    #: The device accepted the value, but the read after the write failed.
    UNCONFIRMED = "unconfirmed"
    #: The device shows the value as clear text. Replace the secret at its source.
    NOT_ENCRYPTED = "not_encrypted"


class SecretState(str, Enum):
    """How the device shows a field after the write."""

    #: The device shows text that it encrypted with its master key.
    ENCRYPTED = "encrypted"
    #: The device accepted the change, but it does not show the field. Some roles see only
    #: ``****``. REST also ignores a field that the object does not have, so examine the name
    #: of the field.
    NOT_SHOWN = "not_shown"


# errors.md "Errors of a secret": the class of the taxonomy of each reason.
_CLASS = {
    "no_resolver": "missing-input",
    "not_found": "missing-input",
    "not_allowed": "denied",
    "resolver_failed": "unavailable",
    "not_written": "not-found",
    "refused": "refused",
    "uncertain": "in-doubt",
    "unconfirmed": "in-doubt",
    "not_encrypted": "integrity",
}


class SecretError(_errors.BigipError):
    """A secret is not available or is not on the device. The message never has the value.

    The error is also the type of the taxonomy of its reason, as errors.md "Errors of a
    secret" says: ``not_found`` is a :class:`~bigip_control.errors.MissingInputError`,
    ``uncertain`` an :class:`~bigip_control.errors.InDoubtError`, and so on. The code is
    ``bigip.secret.`` and the reason with hyphens.
    """

    reason: SecretReason

    def __new__(cls, reason: SecretReason, message: str) -> SecretError:
        if cls is SecretError:
            cls = _BY_CLASS.get(_CLASS.get(SecretReason(reason).value, "invalid"), _SecretInvalid)
        return super().__new__(cls, message)

    def __init__(self, reason: SecretReason, message: str) -> None:
        reason = SecretReason(reason)
        class_ = _CLASS.get(reason.value, "invalid")
        code = f"bigip.secret.{reason.value.replace('_', '-')}"
        if class_ == "in-doubt":
            # A read of the field resolves it; the write is never sent again before it.
            record = replace(
                _errors._legacy("unavailable", code, message, "MaybeDelivered"),
                run=_errors.RunRef(""),
                last_attempt=_errors.LastAttempt("unavailable", "maybe-delivered", code),
            )
        else:
            record = _errors._legacy(class_, code, message)
        _errors.BigipError.__init__(self, record)
        self.reason = reason

    def __str__(self) -> str:
        return self.message


class _SecretMissing(SecretError, _errors.MissingInputError):
    pass


class _SecretInvalid(SecretError, _errors.InvalidError):
    pass


class _SecretDenied(SecretError, _errors.DeniedError):
    pass


class _SecretUnavailable(SecretError, _errors.UnavailableError):
    def __init__(self, reason: SecretReason, message: str) -> None:
        SecretError.__init__(self, reason, message)
        self.errno = _errno.ECONNREFUSED
        self.strerror = message


class _SecretNotFound(SecretError, _errors.NotFoundError):
    pass


class _SecretRefused(SecretError, _errors.RefusedError):
    pass


class _SecretInDoubt(SecretError, _errors.InDoubtError):
    pass


class _SecretIntegrity(SecretError, _errors.IntegrityError):
    pass


_BY_CLASS: dict[str, type[SecretError]] = {
    "missing-input": _SecretMissing,
    "invalid": _SecretInvalid,
    "denied": _SecretDenied,
    "unavailable": _SecretUnavailable,
    "not-found": _SecretNotFound,
    "refused": _SecretRefused,
    "in-doubt": _SecretInDoubt,
    "integrity": _SecretIntegrity,
}


@dataclass(frozen=True)
class SecretToken:
    """Says which secret a field uses. Put it in a plan in place of the value.

    ``secret`` is a name that the resolver of the driver, or the map of an agent, has. A name
    can have only letters, digits, ``.``, ``_`` and ``-``. With a ``source``, ``secret`` is a
    location in that source, such as a path in a store or the ARN of a secret in AWS::

        SecretToken("checkout-probe")
        SecretToken("kv/shop/probe#password", source="openbao")

    A plan and a driver refuse a path that has no ``source``.
    """

    secret: str
    source: str | None = None
    version: str | None = None

    def __str__(self) -> str:
        source = "" if self.source is None else f" in {self.source}"
        version = "" if self.version is None else f" version {self.version}"
        return self.secret + source + version

    def to_wire(self) -> dict[str, str]:
        """The JSON form that a plan contains."""
        fields = {"source": self.source, "secret": self.secret, "version": self.version}
        return {name: value for name, value in fields.items() if value is not None}


@dataclass(frozen=True)
class SecretLookup:
    """What a resolver needs to get one secret.

    Without a :class:`SecretMap`, ``location`` is the text of the token, and ``kind``,
    ``settings`` and ``application`` are empty.
    """

    #: Where the secret is, for example its path in a store or its name.
    location: str
    #: The name of the source in the token or in the map, or empty text.
    source: str = ""
    #: The version to get, or None if the store selects it.
    version: str | None = None
    #: The kind of the source in the map, for example ``vault``.
    kind: str = ""
    #: The other fields of the source in the map, for example its address and role.
    settings: Mapping[str, str] = field(default_factory=dict)
    #: The application that uses the secret.
    application: str = ""


class SecretMap:
    """Where an agent gets each secret, and which application can use it.

    You maintain the map on the agent, usually as TOML. It has no secret value.
    """

    def __init__(self, fields: Mapping[str, object]) -> None:
        """Use the fields that the TOML text has. Raises :class:`.adaptor.DriverError`."""
        self._fields = _request("secret_map", dict(fields))

    @classmethod
    def loads(cls, text: str) -> SecretMap:
        """Read the map from TOML text. Raises :class:`.adaptor.DriverError`."""
        found = cls.__new__(cls)
        found._fields = _request("secret_map", text)
        return found

    @property
    def sources(self) -> dict[str, str]:
        """The kind of each source, by the name of the source."""
        return {name: source["kind"] for name, source in self._fields["sources"].items()}

    @property
    def names(self) -> tuple[str, ...]:
        """The names that a token can use without a source."""
        return tuple(self._fields["secrets"])

    def lookup(self, application: str, token: SecretToken) -> SecretLookup:
        """Find the source and the location of a token. Does not connect to the source."""
        if not isinstance(token, SecretToken):
            raise TypeError(f"expected a SecretToken, not {type(token).__name__}")
        answer, = _request("secret_lookup", {
            "map": self._fields, "application": application, "tokens": [token.to_wire()],
        })
        if "refusal" in answer:
            refusal = answer["refusal"]
            raise SecretError(SecretReason(refusal["reason"]), refusal["message"])
        return SecretLookup(**answer["lookup"])

    def __eq__(self, other: object) -> bool:
        return self._fields == other._fields if isinstance(other, SecretMap) else NotImplemented

    def __repr__(self) -> str:
        return f"SecretMap(sources={sorted(self.sources)}, names={sorted(self.names)})"

    def to_wire(self) -> dict[str, object]:
        """The fields of the map in their JSON form."""
        return dict(self._fields)


class SecretValue:
    """The value of one secret. Use it in a ``with`` statement.

    The end of the statement overwrites the memory of the value. ``str()``, ``repr()``,
    ``pickle`` and ``json`` do not give the value. Python cannot overwrite a ``str``, so the
    text from the source and from :meth:`reveal` stays in memory until Python uses that
    memory again.
    """

    __slots__ = ("_data",)

    def __init__(self, value: str | bytes | bytearray) -> None:
        if not isinstance(value, (str, bytes, bytearray)):
            raise TypeError(f"a secret is text or bytes, not {type(value).__name__}")
        self._data = bytearray(value.encode() if isinstance(value, str) else value)

    def reveal(self) -> str:
        """The secret as text."""
        return self._data.decode()

    def reveal_bytes(self) -> bytes:
        """The secret as bytes."""
        return bytes(self._data)

    def clear(self) -> None:
        """Overwrite the value."""
        self._data[:] = bytes(len(self._data))
        self._data.clear()

    def __len__(self) -> int:
        return len(self._data)

    def __enter__(self) -> SecretValue:
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None,
    ) -> None:
        self.clear()

    def __repr__(self) -> str:
        return "SecretValue(hidden)"

    def __reduce__(self) -> Any:
        raise TypeError("a SecretValue cannot be saved")


#: What a resolver returns. None says that it does not have the secret.
Found = Union[str, bytes, SecretValue, None]


class SecretResolver(Protocol):
    """Gets secrets from one place, for example a store or a file.

    Write a class with this method for your store. It does not need this base. The driver
    calls it one time for each token in a change. The call can block, so give it a timeout.
    """

    def resolve(self, lookup: SecretLookup) -> Found:
        """Return the value, or None if this place does not have the secret.

        An exception says that the place cannot answer.
        """


#: A resolver, or a function that does the same.
SecretSource = Union[SecretResolver, Callable[[SecretLookup], Found]]


def resolve(resolver: SecretSource | None, token: SecretToken) -> SecretValue:
    """Get the value of a token as a driver does. Raises :class:`SecretError`.

    The library calls this for its own drivers. Use it if you write a driver or an agent
    that sends secrets itself, and clear the value after the request.
    """
    if not isinstance(token, SecretToken):
        raise TypeError(f"expected a SecretToken, not {type(token).__name__}")
    if resolver is None:
        raise SecretError(SecretReason.NO_RESOLVER, f"{token} needs a driver with a secret resolver")
    return _ask(resolver, SecretLookup(token.secret, token.source or "", token.version), token)


def _function(resolver: SecretSource) -> Callable[[SecretLookup], Found]:
    return getattr(resolver, "resolve", resolver)


def _ask(resolver: SecretSource, lookup: SecretLookup, token: SecretToken) -> SecretValue:
    try:
        found = _function(resolver)(lookup)
        value = found if found is None or isinstance(found, SecretValue) else SecretValue(found)
    except SecretError:
        # An agent is also a resolver, and its error already has a reason.
        raise
    except Exception as error:
        raise SecretError(SecretReason.RESOLVER_FAILED, f"the secret resolver failed for {token}") from error
    if value is None:
        raise SecretError(SecretReason.NOT_FOUND, f"the secret resolver does not have {token}")
    if not value or value._data.startswith(b"$M$") or not _is_text(value._data):
        value.clear()
        raise SecretError(
            SecretReason.INVALID_VALUE, f"the value for {token} is empty, is not text or starts with $M$",
        )
    return value


def _is_text(data: bytearray) -> bool:
    try:
        data.decode()
    except UnicodeDecodeError:
        return False
    return True


def _without_version(lookup: SecretLookup) -> None:
    # To ignore the version would write a different value without a message.
    if lookup.version is not None:
        raise ValueError("this resolver has no versions")


def _variable(prefix: str, location: str) -> str:
    return prefix + re.sub("[^A-Za-z0-9]", "_", location).upper()


class EnvSecretResolver:
    """Gets secrets from the environment variables of the program.

    The secret ``checkout-probe`` is in ``CHECKOUT_PROBE``, and ``kv/shop/api#key`` is in
    ``KV_SHOP_API_KEY``. The prefix, for example ``BIGIP_``, goes in front of each name. Use
    one if a person that you do not trust can write the tokens.
    """

    def __init__(self, prefix: str = "") -> None:
        self.prefix = prefix

    def resolve(self, lookup: SecretLookup) -> Found:
        _without_version(lookup)
        return os.environ.get(_variable(self.prefix, lookup.location))


class DotEnvSecretResolver:
    r"""Gets secrets from a ``.env`` file. The names are the same as for :class:`EnvSecretResolver`.

    This reads the file for each secret. Make sure that only your account can read it.

    A line is ``NAME=value``, also after ``export``. A ``#`` starts a comment at the start of
    a line or after a space. Text in ``'`` is used as it is. Text in ``"`` can have ``\n``,
    ``\r``, ``\t``, ``\"``, ``\\`` and ``\$``. A ``$`` has no special meaning, and a value is
    always on one line. The last line with a name wins.
    """

    _ESCAPES = {"n": "\n", "r": "\r", "t": "\t", '"': '"', "\\": "\\", "$": "$"}

    def __init__(self, path: str | os.PathLike[str] = ".env", prefix: str = "") -> None:
        self.path = path
        self.prefix = prefix

    def resolve(self, lookup: SecretLookup) -> Found:
        _without_version(lookup)
        return _find(self.path, _variable(self.prefix, lookup.location), self._line)

    @classmethod
    def _line(cls, line: str) -> tuple[str, str] | None:
        name, equals, text = line.removeprefix("export ").partition("=")
        text = text.strip()
        if text[:1] == "'":
            found = re.fullmatch(r"'([^']*)'\s*(?:#.*)?", text)
        elif text[:1] == '"':
            found = re.fullmatch(r'"((?:[^"\\]|\\.)*)"\s*(?:#.*)?', text)
        else:
            return (name.rstrip(), re.split(r"(?:^|\s)#", text, maxsplit=1)[0].rstrip()) if equals else None
        if found is None:
            return None
        value = found[1]
        if text[0] == '"':
            value = re.sub(r"\\(.)", lambda escape: cls._ESCAPES.get(escape[1], escape[0]), value)
        return name.rstrip(), value


class KeyValueSecretResolver:
    """Gets secrets from a file with one ``name=value`` on each line.

    The name is the exact text of the token, for example ``checkout-probe`` or
    ``kv/shop/api#key``. The value is all the text after the first ``=``, without the spaces
    at its start and end. Quotes have no special meaning. An empty line and a line that
    starts with ``#`` have no effect. The last line with a name wins.

    This reads the file for each secret. Make sure that only your account can read it.
    """

    def __init__(self, path: str | os.PathLike[str]) -> None:
        self.path = path

    def resolve(self, lookup: SecretLookup) -> Found:
        _without_version(lookup)
        return _find(self.path, lookup.location, self._line)

    @staticmethod
    def _line(line: str) -> tuple[str, str] | None:
        name, equals, value = line.partition("=")
        return (name.rstrip(), value.strip()) if equals else None


def _find(
    path: str | os.PathLike[str], wanted: str, read: Callable[[str], tuple[str, str] | None],
) -> str | None:
    """Return the last value for a name. Each line must be correct."""
    found = None
    with open(path, encoding="utf-8") as file:
        for number, line in enumerate(file, 1):
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            pair = read(line)
            if pair is None or not pair[0]:
                raise ValueError(f"line {number} is not a name, = and a value")
            if pair[0] == wanted:
                found = pair[1]
    return found


class ArgumentSecretResolver:
    """Gets secrets from the arguments of the program, which are ``sys.argv`` by default.

    The argument is ``--secret NAME=VALUE`` or ``--secret=NAME=VALUE``. The name is the exact
    text of the token. The last argument with a name wins, and ``--`` ends the arguments that
    this reads. An argument that is not correct raises ValueError.

    Other users of the computer can see the arguments of a program, and a shell can keep them
    in its history. Use this for a test, and a file or a store for other work.
    """

    def __init__(self, arguments: Iterable[str] | None = None) -> None:
        self._secrets: dict[str, str] = {}
        rest = iter(sys.argv[1:] if arguments is None else arguments)
        for argument in rest:
            if argument == "--":
                break
            if argument == "--secret":
                pair = next(rest, "")
            elif argument.startswith("--secret="):
                pair = argument.removeprefix("--secret=")
            else:
                continue
            name, equals, value = pair.partition("=")
            if not (name and equals):
                raise ValueError("an argument after --secret must have the form NAME=VALUE")
            self._secrets[name] = value

    def resolve(self, lookup: SecretLookup) -> Found:
        _without_version(lookup)
        return self._secrets.get(lookup.location)


class ChainSecretResolver:
    """Asks other resolvers in order, and returns the first value.

    It asks the next resolver only if one does not have the secret. A resolver that fails
    stops the search, because the next one can have an old value.
    """

    def __init__(self, *resolvers: SecretSource) -> None:
        self._resolvers = resolvers

    def resolve(self, lookup: SecretLookup) -> Found:
        for resolver in self._resolvers:
            found = _function(resolver)(lookup)
            if found is not None:
                return found
        return None


class SecretAgent:
    """A secret map, with a resolver for each kind of source.

    Use it in an agent that serves the plans of more than one application. The map gives a
    name to each secret, and says which application can use it. Then give the driver the
    resolver for one application::

        agent = SecretAgent(SecretMap.loads(text), {"vault": VaultSecretResolver(client)})
        agent.check("shop", SecretToken("checkout-probe"))  # before the first write
        driver = IControlRest(host, user, password, secrets=agent.for_application("shop"))
    """

    def __init__(self, secret_map: SecretMap, resolvers: Mapping[str, SecretSource]) -> None:
        self.map = secret_map
        self._resolvers = dict(resolvers)

    def for_application(self, application: str) -> Callable[[SecretLookup], SecretValue | None]:
        """The resolver for the driver that writes for one application.

        It returns None if the source does not have the secret, so a chain can ask another
        resolver. A refusal of the map stops the chain.
        """
        def resolve(lookup: SecretLookup) -> SecretValue | None:
            try:
                return self.get(application, SecretToken(lookup.location, lookup.source or None, lookup.version))
            except SecretError as error:
                if error.reason is SecretReason.NOT_FOUND:
                    return None
                raise

        return resolve

    def check(self, application: str, token: SecretToken) -> None:
        """Make sure that the agent can supply a secret now. Raises :class:`SecretError`.

        This gets the value and discards it, because only a read shows that the source
        gives the secret.
        """
        self.get(application, token).clear()

    def get(self, application: str, token: SecretToken) -> SecretValue:
        """Get the value of a secret. Raises :class:`SecretError`.

        A driver that has a resolver from :meth:`for_application` calls this itself.
        """
        lookup = self.map.lookup(application, token)
        resolver = self._resolvers.get(lookup.kind)
        if resolver is None:
            raise SecretError(
                SecretReason.NO_RESOLVER, f"{token} needs a secret resolver for the kind {lookup.kind}",
            )
        return _ask(resolver, lookup, token)


def _request(operation: str, payload: object) -> Any:
    from bigip_control._protocol import request

    return request(operation, payload)


def _encode(value: object) -> object:
    """Encode the types of this module in JSON. This is the ``default`` of ``json.dumps``."""
    if isinstance(value, (SecretToken, SecretMap)):
        return value.to_wire()
    raise TypeError(f"{type(value).__name__} cannot be in a plan")
