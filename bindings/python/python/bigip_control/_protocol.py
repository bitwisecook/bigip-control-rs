# SPDX-License-Identifier: MIT

"""Requests of the binding protocol, with the errors of the library."""

import json
from typing import Any, cast

from bigip_control import invoke
from bigip_control._native import Providers, RestDriver, TmshDriver, invoke_driver
from bigip_control.errors import BigipError, _make, _record_from_fields
from bigip_control.secret import _encode


def request(operation: str, payload: object) -> Any:
    """Run one operation that needs no device."""
    return result(invoke(operation, payload))


def call(
    driver: RestDriver | TmshDriver, operation: str, fields: dict[str, object],
    providers: Providers | None, timeout: float | None = None,
) -> Any:
    """Run one operation on a driver. An exception of your own exchange is the ``__cause__``."""
    envelope = json.dumps({"version": 1, "operation": operation, "input": fields}, default=_encode)
    reply, raised = invoke_driver(driver, envelope, providers, timeout)
    try:
        return result(json.loads(reply))
    except BigipError as error:
        raise error from raised or error.__cause__


def result(response: dict[str, object]) -> Any:
    """Return the result in an answer, or raise its error."""
    if "error" not in response:
        return response["result"]
    error = cast(dict[str, Any], response["error"])
    detail = error.get("detail") or {}
    if "tmsh" in detail:
        from bigip_control.driver.tmsh import ChangeError

        raise ChangeError(_record_from_fields(error))
    if detail:
        from bigip_control.driver.declared import _failure

        raise _failure(error)
    raise _make(error)
