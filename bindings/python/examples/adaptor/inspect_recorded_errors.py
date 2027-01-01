# SPDX-License-Identifier: MIT

"""Inspect Python errors decoded from the Rust-generated cross-language fixture."""

import argparse
import json
from collections.abc import Callable
from functools import partial
from pathlib import Path
from typing import Any, Never

from bigip_control.errors import DeadlineError, IntegrityError, InternalError, LostRaceError, NotFoundError


# Make an error from its saved record. Each language of the library reads the same records.
def replay_fixture(record: dict[str, Any]) -> Never:
    # This decoder is for test setup. Applications receive the exception from an SDK call.
    from bigip_control.errors import _make

    raise _make(record)


def inspect_deadline(operation: Callable[[], Never]) -> None:
    try:
        # The time was over before the library sent the change.
        operation()
    except DeadlineError as error:
        assert type(error) is DeadlineError
        assert (error.code, error.delivery) == ("bigip.run.deadline", "not-sent")
        assert error.retry == "never" and not error.retryable()
        print(f"Deadline: {error.code}; {error.delivery}")


def inspect_lost_race(operation: Callable[[], Never]) -> None:
    try:
        # Another run changed the objects first. The error names that run. Load again before the
        # next try.
        operation()
    except LostRaceError as error:
        assert type(error) is LostRaceError and error.winner == "run-7.2"
        assert error.code == "bigip.fence.lost-race" and error.retry == "refresh"
        assert not error.retryable()
        print(f"Lost race: {error.code}; winner {error.winner}")


def inspect_integrity(operation: Callable[[], Never]) -> None:
    try:
        # A saved record does not match its digest. The Python cause gives the first error.
        operation()
    except IntegrityError as error:
        cause = error.__cause__
        assert type(error) is IntegrityError and isinstance(cause, NotFoundError)
        assert error.code == "bigip.audit.integrity" and cause.code == "bigip.rest.404"
        assert error.retry == "never" and not error.retryable()
        print(f"Integrity: {error.code}; cause {cause.code}")


def inspect_internal(operation: Callable[[], Never]) -> None:
    try:
        # This is a fault of the library, and not of the device. Report it.
        operation()
    except InternalError as error:
        assert type(error) is InternalError and isinstance(error, RuntimeError)
        assert error.code == "bigip.c.panic" and error.operation == "adaptor.commit"
        assert error.retry == "never" and not error.retryable()
        print(f"Internal: {error.code}; retry {error.retry}")


def main(path: Path) -> None:
    # Read the records and give each of them to its function.
    fixture = json.loads(path.read_text(encoding="utf-8"))
    records = {case["name"]: case["record"] for case in fixture["cases"]}
    for key, inspect in (
        ("deadline", inspect_deadline),
        ("lost-race", inspect_lost_race),
        ("integrity-with-cause", inspect_integrity),
        ("internal", inspect_internal),
    ):
        inspect(partial(replay_fixture, records[key]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path, help="the checked-in bindings/tests/errors.json fixture")
    main(parser.parse_args().fixture)
