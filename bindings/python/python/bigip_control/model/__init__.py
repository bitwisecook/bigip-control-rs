# SPDX-License-Identifier: MIT

"""BIG-IP paths as subclasses of ``str``, object keys and monitor policies."""

from __future__ import annotations

from dataclasses import dataclass


def _parts(path: str, minimum: int) -> list[str]:
    parts = path.split("/")[1:]
    if not path.startswith("/") or len(parts) < minimum or any(
        part in ("", ".", "..") for part in parts
    ):
        raise ValueError(f"expected a qualified BIG-IP path: {path!r}")
    return parts


class Partition(str):
    """An administrative partition name."""

    def __new__(cls, name: str) -> Partition:
        if "/" in name or name in ("", ".", ".."):
            raise ValueError(f"expected a BIG-IP partition name: {name!r}")
        return super().__new__(cls, name)

    @property
    def root(self) -> Folder:
        """The root folder of the partition."""
        return Folder(f"/{self}")


class Folder(str):
    """A qualified folder path that includes the partition."""

    def __new__(cls, path: str) -> Folder:
        _parts(path, 1)
        return super().__new__(cls, path)

    @property
    def partition(self) -> Partition:
        return Partition(self.split("/")[1])

    @property
    def segments(self) -> tuple[str, ...]:
        """Folder names after the partition, in order."""
        return tuple(self.split("/")[2:])

    @property
    def parent(self) -> Folder | None:
        return Folder(self.rsplit("/", 1)[0]) if self.segments else None


class ObjectPath(str):
    """The qualified path of an object in one authority."""

    def __new__(cls, path: str) -> ObjectPath:
        _parts(path, 2)
        return super().__new__(cls, path)

    @property
    def partition(self) -> Partition:
        return self.folder.partition

    @property
    def folder(self) -> Folder:
        return Folder(self.rsplit("/", 1)[0])

    @property
    def name(self) -> str:
        """The name of the object, without its folder."""
        return self.rsplit("/", 1)[1]

    @classmethod
    def from_identity(cls, partition: str, name: str) -> ObjectPath | None:
        """Return the path, or None if the name is not a qualified path in the partition."""
        try:
            path = cls(name)
        except ValueError:
            return None
        return path if path.partition == partition else None

    def resolve(self, reference: str) -> ObjectPath:
        """Return a reference as a full path. A local name resolves to the folder of this object."""
        return ObjectPath(reference if reference.startswith("/") else f"{self.folder}/{reference}")


@dataclass(frozen=True)
class ObjectId:
    """The key of an object: its authority, its kind and its name.

    The kind is in catalogue form, such as ``"ltm/pool"``. The name is usually a
    full path, and its first folder is the partition.
    """

    authority: str
    kind: str
    name: str

    @property
    def path(self) -> ObjectPath | None:
        """The full path, or None if the authority did not supply one."""
        try:
            return ObjectPath(self.name)
        except ValueError:
            return None

    @property
    def partition(self) -> Partition | None:
        """The first folder of the name, or None if the name is not a full path."""
        path = self.path
        return path.partition if path is not None else None

    @classmethod
    def from_path(cls, authority: str, kind: str, path: str) -> ObjectId:
        """Build a key from a full path."""
        return cls(authority, kind, str(ObjectPath(path)))


@dataclass(frozen=True)
class MonitorPolicy:
    """A parsed monitor expression.

    ``minimum`` is the number of monitors that must succeed, or None if the mode has
    no quorum.
    """

    mode: str
    monitors: tuple[str, ...]
    minimum: int | None


def parse_monitor_policy(expression: str) -> MonitorPolicy:
    """Parse a tmsh monitor expression. Opens no connection."""
    from bigip_control._protocol import request

    policy = request("monitor_policy", expression)
    return MonitorPolicy(policy["mode"], tuple(policy.get("monitors", ())), policy.get("minimum"))
