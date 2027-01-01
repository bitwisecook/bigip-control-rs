# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""What a device tells about its software, its management network and Declarative Onboarding (DO).

``Device.software_inventory``, ``network_settings``, ``onboarding_extension``, ``onboarding_preview``,
``onboarding_changes`` and ``onboarding_task`` give these classes.
"""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from ipaddress import IPv4Address, IPv6Address, ip_address
from types import MappingProxyType
from typing import TYPE_CHECKING, Any, Literal, TypeAlias

if TYPE_CHECKING:
    from bigip_control import FieldState, Key


@dataclass(frozen=True, slots=True, kw_only=True)
class DnsSettings:
    """The DNS lists of the management network. In a change, ``None`` leaves a list as it is."""

    name_servers: tuple[IPv4Address | IPv6Address, ...] | None = None
    search: tuple[str, ...] | None = None


@dataclass(frozen=True, slots=True, kw_only=True)
class NtpSettings:
    """The NTP servers of the management network, by address or by name."""

    servers: tuple[str, ...] | None = None


@dataclass(frozen=True, slots=True)
class SoftwareRelease:
    product: str
    version: str
    build: str


@dataclass(frozen=True, slots=True)
class SoftwareImage:
    """An ISO file on the device."""

    name: str
    release: SoftwareRelease | None
    #: Whether the device verified the file.
    verified: bool | None


@dataclass(frozen=True, slots=True)
class SoftwareVolume:
    """A boot volume, and its last installation."""

    name: str
    #: Whether the device runs from it.
    active: bool | None
    release: SoftwareRelease | None
    empty: bool
    #: The status of the last installation, in the words of the device.
    status: str | None


@dataclass(frozen=True, slots=True)
class SoftwareInventory:
    """The ISO files and the boot volumes of a device."""

    images: tuple[SoftwareImage, ...]
    volumes: tuple[SoftwareVolume, ...]


@dataclass(frozen=True, slots=True)
class OnboardingExtension:
    """The Declarative Onboarding extension of a device, and the range of schemas that it takes."""

    version: str
    schema_current: str
    schema_minimum: str


@dataclass(frozen=True, slots=True)
class OnboardingTask:
    """What a device reports about one task."""

    id: str
    #: ``unknown`` gives no evidence of a result.
    state: Literal["running", "succeeded", "failed", "unknown"]
    #: The code in the result, which can differ from the HTTP status.
    result_code: int | None
    #: Whether the reply reports a rollback, which can be incomplete.
    rolled_back: bool
    #: The identifier of the BIG-IP message.
    message_id: str | None


@dataclass(frozen=True, slots=True)
class OnboardingEntry:
    """An entry of a document, with the names of its properties."""

    class_name: str
    #: ``None`` for the tenant itself.
    name: str | None
    properties: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class OnboardingRefusal:
    """Why Declarative Onboarding did not read the device."""

    code: int
    reasons: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class OnboardingObjectEffect:
    """A deployment can remove or create an object that the document does not name."""

    kind: Literal["remove", "may-remove", "create"]
    class_name: str
    name: str
    text: str

    def __str__(self) -> str:
        return self.text


@dataclass(frozen=True, slots=True)
class OnboardingCommunityEffect:
    """A deployment removes or creates a number of SNMP communities. Their names are secrets."""

    kind: Literal["remove-communities", "create-communities"]
    count: int
    text: str

    def __str__(self) -> str:
        return self.text


@dataclass(frozen=True, slots=True)
class OnboardingCommunityDifference:
    """The device and the document have different SNMP communities."""

    device: int
    document: int
    text: str

    def __str__(self) -> str:
        return self.text


@dataclass(frozen=True, slots=True)
class OnboardingModuleEffect:
    """A deployment changes the provisioning level of a module."""

    module: str
    old: str
    new: str
    text: str

    def __str__(self) -> str:
        return self.text


#: A change that a deployment can make outside the document. ``str`` gives it as a sentence.
OnboardingSideEffect: TypeAlias = (
    OnboardingObjectEffect | OnboardingCommunityEffect | OnboardingCommunityDifference | OnboardingModuleEffect
)


@dataclass(frozen=True, slots=True)
class OnboardingPreview:
    """The scope of a deployment. It has names and no values."""

    requested: tuple[OnboardingEntry, ...]
    #: The entries of the last deployment: empty if there was none, and ``None`` if it is not known.
    previous: tuple[OnboardingEntry, ...] | None
    #: What Declarative Onboarding reads from the device.
    observed: tuple[OnboardingEntry, ...] | OnboardingRefusal
    #: The classes of the document and of the last one.
    known_classes: tuple[str, ...]
    #: The entries that only the last document has. ``None`` if they are not known.
    possible_restores: tuple[OnboardingEntry, ...] | None
    side_effects: tuple[OnboardingSideEffect, ...]
    #: False if ``side_effects`` has only the classes that the document names.
    side_effects_known: bool
    #: Database variables that the device does not have. A deployment refuses them.
    unknown_variables: tuple[str, ...]
    #: The reason for each database variable with a value that the device does not permit.
    wrong_variables: Mapping[str, str]


@dataclass(frozen=True, slots=True)
class OnboardingFieldChange:
    """A native field that a document sets."""

    #: The JSON pointers of the properties that set it. Empty for an entry that only the device has.
    paths: tuple[str, ...]
    #: The object. ``None`` if the document does not name it.
    key: Key[Any] | None
    field: str
    #: ``extra`` is an entry that only the device has. Nothing compares a ``secret``.
    effect: Literal["same", "change", "create", "extra", "secret", "unclear"]
    #: Why the effect is unclear.
    reason: Literal["no_name", "packed", "not_read", "no_type", "form"] | None
    #: The field on the device and in the document. ``None`` if there is none, and for a secret.
    now: FieldState | None
    after: FieldState | None


@dataclass(frozen=True, slots=True)
class OnboardingUnmapped:
    """A property that the library knows no native field for."""

    class_name: str
    #: The JSON pointer of the property.
    path: str


@dataclass(frozen=True, slots=True)
class OnboardingChanges:
    """What a document does to the native fields of a device."""

    fields: tuple[OnboardingFieldChange, ...]
    unmapped: tuple[OnboardingUnmapped, ...]


def _entries(entries: list[dict[str, Any]]) -> tuple[OnboardingEntry, ...]:
    return tuple(OnboardingEntry(one["class"], one["name"], tuple(one["properties"])) for one in entries)


def _side_effect(effect: dict[str, Any]) -> OnboardingSideEffect:
    text = effect["text"]
    match effect["kind"]:
        case "module":
            return OnboardingModuleEffect(effect["module"], effect["from"], effect["to"], text)
        case "other-communities":
            return OnboardingCommunityDifference(effect["device"], effect["document"], text)
        case "remove-communities" | "create-communities" as kind:
            return OnboardingCommunityEffect(kind, effect["count"], text)
        case kind:
            return OnboardingObjectEffect(kind, effect["class"], effect["name"], text)


# The native module calls these functions with the report of the library.


def _network_settings(report: dict[str, Any]) -> DnsSettings | NtpSettings:
    def words(name: str) -> tuple[str, ...] | None:
        return None if report.get(name) is None else tuple(report[name])

    if report["service"] == "ntp":
        return NtpSettings(servers=words("servers"))
    addresses = words("name_servers")
    return DnsSettings(
        name_servers=None if addresses is None else tuple(map(ip_address, addresses)), search=words("search")
    )


def _network_change(settings: DnsSettings | NtpSettings) -> dict[str, Any]:
    match settings:
        case DnsSettings():
            lists = {"service": "dns", "name_servers": settings.name_servers, "search": settings.search}
        case NtpSettings():
            lists = {"service": "ntp", "servers": settings.servers}
        case _:
            raise TypeError("expected DnsSettings or NtpSettings")
    return {
        name: value if isinstance(value, str) else [str(item) for item in value]
        for name, value in lists.items()
        if value is not None
    }


def _software_inventory(report: dict[str, Any]) -> SoftwareInventory:
    def release(one: dict[str, Any]) -> dict[str, Any]:
        found = one["release"]
        return {**one, "release": None if found is None else SoftwareRelease(**found)}

    return SoftwareInventory(
        tuple(SoftwareImage(**release(one)) for one in report["images"]),
        tuple(SoftwareVolume(**release(one)) for one in report["volumes"]),
    )


def _onboarding_preview(report: dict[str, Any]) -> OnboardingPreview:
    previous, observed = report["previous"], report["observed"]
    restores = report["possible_restores"]
    return OnboardingPreview(
        requested=_entries(report["requested"]),
        previous=None if previous["state"] == "unknown" else _entries(previous.get("entries", [])),
        observed=(
            OnboardingRefusal(observed["code"], tuple(observed["reasons"]))
            if observed["state"] == "refused"
            else _entries(observed["entries"])
        ),
        known_classes=tuple(report["known_classes"]),
        possible_restores=None if restores is None else _entries(restores),
        side_effects=tuple(map(_side_effect, report["side_effects"])),
        side_effects_known=report["side_effects_known"],
        unknown_variables=tuple(report["unknown_variables"]),
        wrong_variables=MappingProxyType(report["wrong_variables"]),
    )


def _onboarding_changes(fields: list[tuple[Any, ...]], unmapped: list[tuple[str, str]]) -> OnboardingChanges:
    return OnboardingChanges(
        tuple(OnboardingFieldChange(tuple(paths), *rest) for paths, *rest in fields),
        tuple(OnboardingUnmapped(*one) for one in unmapped),
    )
