# SPDX-License-Identifier: MIT

"""Native string values for BIG-IP administrative paths."""

from __future__ import annotations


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
        """Return the root folder of the partition."""
        return Folder(f"/{self}")


class Folder(str):
    """A qualified administrative folder including its partition."""

    def __new__(cls, path: str) -> Folder:
        _parts(path, 1)
        return super().__new__(cls, path)

    @property
    def partition(self) -> Partition:
        return Partition(self.split("/")[1])

    @property
    def segments(self) -> tuple[str, ...]:
        """Folder names below the partition, in order."""
        return tuple(self.split("/")[2:])

    @property
    def parent(self) -> Folder | None:
        return Folder(self.rsplit("/", 1)[0]) if self.segments else None


class ObjectPath(str):
    """A qualified path identifying an object within one authority."""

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
        """Return the leaf name."""
        return self.rsplit("/", 1)[1]

    @classmethod
    def from_identity(cls, partition: str, name: str) -> ObjectPath | None:
        """Return the path when the object name is qualified in its stated partition."""
        try:
            path = cls(name)
        except ValueError:
            return None
        return path if path.partition == partition else None

    def resolve(self, reference: str) -> ObjectPath:
        """Resolve a local reference within the containing folder."""
        return ObjectPath(reference if reference.startswith("/") else f"{self.folder}/{reference}")
