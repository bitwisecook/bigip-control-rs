# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

from collections.abc import Iterable
from typing import Literal

from bigip_control import Driver

class ListDriver:
    def __init__(self, drivers: Iterable[Driver], *, rule: Literal["ordered"]) -> None: ...

class CachedDriver:
    def __init__(self, driver: Driver, *, max_age: float, max_bytes: int | None = None) -> None: ...
