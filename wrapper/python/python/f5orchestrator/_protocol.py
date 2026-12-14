# SPDX-License-Identifier: MIT

from typing import Any, cast

from . import invoke
from .adaptor import DriverError


def request(operation: str, payload: object) -> Any:
    response = invoke(operation, payload)
    if "error" in response:
        error = cast(dict[str, str], response["error"])
        raise DriverError(error["message"], error["code"], None)
    return response["result"]
