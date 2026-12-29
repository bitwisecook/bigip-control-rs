# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

from collections.abc import Iterable
from typing import Literal

from bigip_control import Driver

class ListDriver:
    def __init__(self, drivers: Iterable[Driver], *, rule: Literal["ordered"]) -> None: ...

class CachedDriver:
    def __init__(self, driver: Driver, *, max_age: float, max_bytes: int | None = None) -> None: ...

class CacheStatus:
    """What a cache holds now."""

    @property
    def entries(self) -> int:
        """Answers that it keeps."""
    @property
    def bytes(self) -> int:
        """Their approximate size."""
    @property
    def hits(self) -> int:
        """Answers that it gave."""
    @property
    def misses(self) -> int:
        """Questions that it asked the device."""
    @property
    def writes(self) -> int:
        """Writes that run or are in doubt. While there is one, the device answers."""
