# SPDX-License-Identifier: MIT

from typing import Any, cast

from bigip_control import invoke
from bigip_control.adaptor import DriverError
from bigip_control.secret import SecretError, SecretReason


def request(operation: str, payload: object) -> Any:
    return result(invoke(operation, payload))


def result(response: dict[str, object]) -> Any:
    """Return the result in an answer, or raise its error."""
    if "error" in response:
        error = cast(dict[str, Any], response["error"])
        if "secret" in error.get("detail", ()):
            raise SecretError(SecretReason(error["detail"]["secret"]["reason"]), error["message"])
        if "tmsh" in error.get("detail", ()):
            from bigip_control.driver.tmsh import ChangeError, Delivery

            raise ChangeError(Delivery(error["detail"]["tmsh"]["delivery"]), error["message"])
        if "detail" in error:
            from bigip_control.driver.declared import _failure

            raise _failure(error)
        raise DriverError(error["message"], None, None, error.get("legacy_code", error["code"]))
    return response["result"]
