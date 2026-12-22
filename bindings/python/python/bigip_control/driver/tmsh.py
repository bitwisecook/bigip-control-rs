# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""tmsh, the command line of BIG-IP.

A :class:`Query` reads any component with :meth:`.adaptor.Adaptor.tmsh`, and a
:class:`Command` changes the device with a :class:`Writer`::

    with_member = Command(Verb.MODIFY, "ltm pool", "/Common/web", arguments=[
        "members", "add", ["192.0.2.1:80", ["description", "web server 1"]]])
    writer = Writer(driver)
    writer.transaction([with_member], Mode.VALIDATE)  # the device finds the errors, and changes nothing
    writer.run(with_member)
    writer.run(Command(Verb.SAVE, "sys config"))

The arguments of a request come after the component and the name. A string is one name,
option or value, and the library adds the necessary quotes. A list is a list or a group of
settings, which tmsh has in braces. A :class:`.secrets.SecretToken` is the place for a secret,
after an option such as ``password``. Only SSH permits it.
"""

from __future__ import annotations

from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field
from enum import Enum
import json
from typing import Any, TypeAlias, Union

from bigip_control import transport
from bigip_control import errors as _errors
from bigip_control._native import ArchiveDriver, NativeDriverError, Providers, TmshDriver
from bigip_control._native import invoke_over as _invoke_over
from bigip_control._native import invoke_tmsh as _invoke_tmsh
from bigip_control.secret import SecretSource, SecretToken, SecretValue, _encode, resolve

Argument: TypeAlias = Union[str, SecretToken, Sequence["Argument"]]


class Action(str, Enum):
    """What a query reads."""

    #: Configuration. Without arguments, the output has all properties.
    LIST = "list"
    #: State or statistics, with exact numbers.
    SHOW = "show"
    #: The manual page.
    HELP = "help"


class Verb(str, Enum):
    """The first word of a command. The device decides if a component accepts it."""

    CP = "cp"
    CREATE = "create"
    DELETE = "delete"
    GENERATE = "generate"
    INSTALL = "install"
    LOAD = "load"
    MODIFY = "modify"
    MV = "mv"
    PUBLISH = "publish"
    RESET_STATS = "reset-stats"
    RESTART = "restart"
    REVOKE = "revoke"
    RUN = "run"
    SAVE = "save"
    SEND_MAIL = "send-mail"
    START = "start"
    STOP = "stop"
    UNINSTALL = "uninstall"
    #: Restarts the device. It has no component. An argument can select a slot or a volume.
    REBOOT = "reboot"
    #: Stops the device. It has no component. An argument can select a slot.
    SHUTDOWN = "shutdown"
    #: Writes the output of a query to a file. Use :meth:`Command.to_file`.
    SAVE_TO_FILE = "save-to-file"


class Mode(str, Enum):
    """What the device does with a transaction or a configuration."""

    #: Finds the errors, and changes nothing.
    VALIDATE = "validate"
    #: Makes all the changes or none.
    APPLY = "apply"


class Delivery(str, Enum):
    """How far a change came."""

    #: The device did not get the change.
    NOT_SENT = "NotSent"
    #: The result is not known. Read the objects before you send another change.
    MAYBE_DELIVERED = "MaybeDelivered"
    #: The device refused the change.
    ANSWERED = "Answered"


class ChangeError(_errors.BigipError):
    """The device did not confirm a change. The message has no value of a secret.

    It is a :class:`~bigip_control.errors.BigipError` of the class ``unavailable``, and is
    never retryable. For one minor version ``delivery`` is a :class:`Delivery`. If your own
    driver raised an exception, it is the ``__cause__``.
    """

    def __init__(self, delivery: Delivery, message: str, *, _record: _errors._Record | None = None) -> None:
        super().__init__(_record or _errors._legacy("unavailable", "bigip.driver.failed", message, delivery.value))
        self._change_delivery = delivery

    @property
    def delivery(self) -> Delivery:  # type: ignore[override]
        """How far the change came."""
        return self._change_delivery

    def __str__(self) -> str:
        return self.message


def _arguments(arguments: Iterable[Argument]) -> tuple[Argument, ...]:
    if isinstance(arguments, (str, bytes)):
        raise TypeError("arguments must be a list of arguments, not one string")
    result: list[Argument] = []
    for argument in arguments:
        if isinstance(argument, (str, SecretToken)):
            result.append(argument)
        elif isinstance(argument, Sequence) and not isinstance(argument, (bytes, bytearray)):
            result.append(_arguments(argument))
        else:
            raise TypeError(f"a tmsh argument cannot be {type(argument).__name__}")
    return tuple(result)


def _present(**fields: object) -> dict[str, object]:
    return {name: value for name, value in fields.items() if value is not None}


@dataclass(frozen=True, slots=True)
class Query:
    """A read of one component.

    ``component`` is for example ``ltm pool``, a module such as ``ltm``, or ``/`` for all
    modules. Without a ``name`` and a ``pattern``, the query reads the objects in all folders.
    """

    component: str
    #: One object. The library refuses a pattern here.
    name: str | None = None
    action: Action = field(default=Action.LIST, kw_only=True)
    #: The objects with a name that agrees, such as ``/Common/web*``.
    pattern: str | None = field(default=None, kw_only=True)
    #: The objects in one folder and in the folders below it.
    folder: str | None = field(default=None, kw_only=True)
    #: For example the names of properties.
    arguments: Sequence[Argument] = field(default=(), kw_only=True)
    #: Leaves out each setting that has its default value, as a saved configuration does.
    without_defaults: bool = field(default=False, kw_only=True)

    def __post_init__(self) -> None:
        object.__setattr__(self, "action", Action(self.action))
        object.__setattr__(self, "arguments", _arguments(self.arguments))

    def _wire(self) -> dict[str, object]:
        return _present(
            action=self.action, component=self.component, name=self.name, pattern=self.pattern,
            folder=self.folder, arguments=self.arguments, without_defaults=self.without_defaults)


@dataclass(frozen=True, slots=True)
class Command:
    """A command that can change a device.

    ``component`` is for example ``ltm pool``. Only a reboot and a shutdown have none.
    """

    verb: Verb
    component: str | None = None
    #: One object. The library refuses a name that can select more than one. Without a name
    #: and a pattern, a verb such as ``RESET_STATS`` operates on all the objects.
    name: str | None = None
    #: **Each** object of one folder with a name that agrees, such as ``/Common/web*``.
    pattern: str | None = field(default=None, kw_only=True)
    #: What follows the name.
    arguments: Sequence[Argument] = field(default=(), kw_only=True)
    #: Only for :meth:`to_file`.
    query: Query | None = field(default=None, kw_only=True)
    #: Only for :meth:`to_file`.
    file: str | None = field(default=None, kw_only=True)

    def __post_init__(self) -> None:
        object.__setattr__(self, "verb", Verb(self.verb))
        object.__setattr__(self, "arguments", _arguments(self.arguments))

    @classmethod
    def to_file(cls, query: Query, file: str) -> Command:
        """Write the output of a ``SHOW`` query to a new file in ``/shared`` on the device.

        ``file`` is a name without a folder. Only some components accept this.
        """
        return cls(Verb.SAVE_TO_FILE, query=query, file=file)

    def _wire(self) -> dict[str, object]:
        fields = _present(
            verb=self.verb, component=self.component, name=self.name, pattern=self.pattern,
            query=self.query and self.query._wire(), file=self.file)
        if self.arguments:
            fields["arguments"] = self.arguments
        return fields


@dataclass(frozen=True, slots=True)
class Entry:
    """One object in an output."""

    #: The text before the brace, such as ``ltm pool web``.
    header: str
    #: The name with its folder, if the object has one.
    name: str | None
    #: The text in the braces. For an iRule, this is its source.
    body: str
    #: Names and values in their order, as tmsh writes them. A value that is a list or a group
    #: has its braces. The source of an iRule has no settings.
    settings: tuple[tuple[str, str], ...]


@dataclass(frozen=True, slots=True)
class Output:
    """The output of a query."""

    #: The text as tmsh wrote it, without the warnings.
    text: str
    #: For example that a component is deprecated.
    warnings: tuple[str, ...]
    #: The options that the library added and the component accepted. Without ``raw``, tmsh can
    #: round a number.
    options: tuple[str, ...]
    #: The objects, or None if the text is a table or other text.
    entries: tuple[Entry, ...] | None


def _request(
    driver: transport.Driver | TmshDriver,
    operation: str,
    fields: dict[str, object],
    providers: Providers | None,
) -> Any:
    from bigip_control._protocol import result
    from bigip_control.adaptor import DriverError

    if isinstance(driver, TmshDriver):
        envelope = json.dumps({"version": 1, "operation": operation, "input": fields}, default=_encode)
        return result(json.loads(_invoke_tmsh(driver, envelope, providers)))
    if providers is not None:
        raise TypeError("providers require a TmshDriver")
    if not isinstance(driver, transport.Exchange):
        raise TypeError("expected a TmshDriver or Exchange")
    envelope = json.dumps({"version": 1, "operation": operation, "input": fields}, default=_encode)
    answer, cause = _invoke_over(driver, envelope)
    try:
        return result(json.loads(answer))
    except (ChangeError, DriverError) as error:
        raise error from cause


def read(
    driver: transport.Driver | TmshDriver, query: Query, *, providers: Providers | None = None,
) -> Output:
    """Read through a new connection. See :meth:`.adaptor.Adaptor.tmsh`."""
    if isinstance(driver, ArchiveDriver):
        raise TypeError("an archive has no tmsh")
    output = _request(driver, "tmsh_read", {"query": query._wire()}, providers)
    entries = output["entries"]
    return Output(
        output["text"], tuple(output["warnings"]), tuple(output["options"]),
        None if entries is None else tuple(
            Entry(entry["header"], entry["name"], entry["body"],
                  tuple((name, value) for name, value in entry["settings"]))
            for entry in entries))


def _delivery(error: _errors.BigipError) -> Delivery:
    """The delivery of the record. Without one that is known, the result is not known."""
    known = {"not-sent": Delivery.NOT_SENT, "answered": Delivery.ANSWERED}
    return known.get(error._record.delivery, Delivery.MAYBE_DELIVERED)


def _tokens(arguments: Iterable[Argument]) -> Iterable[SecretToken]:
    for argument in arguments:
        if isinstance(argument, SecretToken):
            yield argument
        elif not isinstance(argument, str):
            yield from _tokens(argument)


class Writer:
    """Changes a device through tmsh.

    Each method sends its change one time. Use your own :class:`.transport.Exchange` or give a
    :class:`~bigip_control.TmshDriver` an SSH or shell-over-REST connection. The ``providers`` supply its
    login credentials, and ``secrets`` resolves tokens in its commands. It does not read the objects before or
    after, and it does not save the configuration. To save it, run :attr:`Verb.SAVE` with the
    component ``sys config``.

    ``limit`` is the longest time for one change, in seconds. Over iControl REST, a request also
    has the limit of its connection.

    Each change raises :class:`ChangeError` if it is not valid or the device did not confirm it,
    and :class:`.secrets.SecretError` if a secret is not available. Then the device did not get
    the change.
    """

    __slots__ = ("_driver", "_providers", "_secrets", "limit")

    def __init__(
        self, driver: TmshDriver | transport.Exchange, *,
        limit: float = 30.0, providers: Providers | None = None, secrets: SecretSource | None = None,
    ) -> None:
        if not isinstance(driver, (TmshDriver, transport.Exchange)):
            raise TypeError("expected a TmshDriver or Exchange")
        if not 0 < limit < float("inf"):
            raise ValueError("the limit must be a positive number of seconds")
        if not isinstance(driver, TmshDriver) and (providers is not None or secrets is not None):
            raise TypeError("providers and secrets require a TmshDriver")
        self._driver = driver
        self._providers = providers
        self._secrets = secrets
        self.limit = limit

    def read(self, query: Query) -> Output:
        """Read any component. Raises :class:`.adaptor.DriverError` if tmsh refuses the query."""
        return read(self._driver, query, providers=self._providers)

    def run(self, command: Command) -> str:
        """Run one command, and return the text that tmsh wrote."""
        return self._change({"action": "run", "command": command._wire()}, [command])

    def transaction(self, commands: Iterable[Command], mode: Mode) -> None:
        """Run commands in one transaction. Each one must create, modify or delete one object."""
        commands = list(commands)
        self._change({
            "action": "transaction", "commands": [command._wire() for command in commands],
            "mode": Mode(mode)}, commands)

    def merge(self, configuration: str, mode: Mode) -> None:
        """Merge configuration text, such as the stanzas of an SCF. This is how to send an iRule.

        Do not send a secret over iControl REST: the process list of the device shows the text
        for a short time.
        """
        self._change({"action": "merge", "configuration": configuration, "mode": Mode(mode)}, [])

    def edit(self, component: str, name: str, mode: Mode, edit: Callable[[str], str]) -> bool:
        """Change the text of one object, as the ``edit`` command of tmsh does.

        ``edit`` gets the text without the default values, and returns the new text. If the text
        is the same, this sends nothing and returns False. A merge does not remove a member of a
        list. Another user can change the object between the read and the merge.
        """
        from bigip_control.adaptor import DriverError

        if not name:
            raise ValueError("an edit needs the name of an object")
        try:
            current = self.read(Query(component, name, without_defaults=True)).text
        except DriverError as error:
            raise ChangeError(Delivery.NOT_SENT, str(error)) from error
        text = edit(current)
        if text == current:
            return False
        self.merge(text, mode)
        return True

    def _change(self, change: dict[str, object], commands: Iterable[Command]) -> str:
        from bigip_control.adaptor import DriverError

        driver = self._driver
        if isinstance(driver, TmshDriver):
            resolver = self._secrets
        else:
            resolver = driver.secrets
        tokens = dict.fromkeys(token for command in commands for token in _tokens(command.arguments))
        values: list[SecretValue] = []
        try:
            for token in tokens:
                values.append(resolve(resolver, token))
            secrets = [{"token": token, "value": value.reveal()} for token, value in zip(tokens, values)]
            output: str = _request(
                driver, "tmsh_change", {"change": change, "limit_seconds": self.limit, "secrets": secrets},
                self._providers,
            )["output"]
            return output
        except DriverError as error:
            raise ChangeError(_delivery(error), str(error)) from error.__cause__
        finally:
            for value in values:
                value.clear()
