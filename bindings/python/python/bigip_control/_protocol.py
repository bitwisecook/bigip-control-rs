# SPDX-License-Identifier: MIT

from typing import Any, cast

from bigip_control import invoke
from bigip_control.adaptor import DriverError
from bigip_control.errors import _record_from_fields


def request(operation: str, payload: object) -> Any:
    return result(invoke(operation, payload))


def result(response: dict[str, object]) -> Any:
    """Return the result in an answer, or raise its error."""
    if "error" in response:
        error = cast(dict[str, Any], response["error"])
        if "tmsh" in error.get("detail", ()):
            from bigip_control.driver.tmsh import ChangeError, Delivery

            record = _record_from_fields(error)
            raise ChangeError(Delivery(error["detail"]["tmsh"]["delivery"]), record.message, _record=record)
        if "detail" in error:
            from bigip_control.driver.declared import _failure

            raise _failure(error)
        record = _record_from_fields(error)
        raise DriverError(record.message, None, None, record.code, _record=record)
    return response["result"]
