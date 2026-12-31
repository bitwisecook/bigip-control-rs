# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Where the core calls a function of the program, and how an async call ends.

The native module uses this module. A call of the async API runs on a thread of
the core, which binds the event loop of the call. A driver, a source or a
resolver of the program can then be sync or async:

- A coroutine runs on the loop of the call.
- A sync function with the place ``ANY`` runs on the thread of the core, so it
  does not stop the loop. One with the place ``CALLER`` runs on the loop.

A call of the sync API has no loop. It accepts only sync functions, and refuses
to start in a thread with a running loop.
"""

from __future__ import annotations

import asyncio
import concurrent.futures
import inspect
import threading
from collections.abc import Callable
from typing import Any

_local = threading.local()

#: How long a thread of the core waits before it checks that the loop still runs.
_TICK = 0.1


def bind(loop: asyncio.AbstractEventLoop | None) -> None:
    """Binds the loop of an async call to this thread of the core."""
    _local.loop = loop


def is_async(function: Any) -> bool:
    """Says whether a function of the program is a coroutine function."""
    return inspect.iscoroutinefunction(function) or inspect.iscoroutinefunction(
        getattr(function, "__call__", None)
    )


def refuse_in_loop() -> None:
    """Refuses a sync call in a thread with a running loop, as ``asyncio.run`` does."""
    if asyncio._get_running_loop() is not None:
        raise RuntimeError(
            "the sync API cannot wait in a thread with a running event loop: use AsyncAdaptor"
        )


def settle(future: asyncio.Future[Any], ok: bool, value: Any) -> None:
    """Completes the future of an async call on its loop. A cancelled wait drops the answer."""
    if future.cancelled() or future.done():
        return
    if ok:
        future.set_result(value)
    else:
        future.set_exception(value)


async def _complete_staging(start: Callable[[], tuple[asyncio.Future[Any], Any]]) -> Any:
    """Drain a cancelled transfer before the caller can close its staging."""
    transfer, control = start()
    try:
        return await asyncio.shield(transfer)
    except asyncio.CancelledError:
        control.cancel()
        while not transfer.done():
            try:
                await asyncio.wait((transfer,))
            except asyncio.CancelledError:
                # A second caller cancellation still cannot release the writer.
                continue
        if not transfer.cancelled():
            transfer.exception()
        raise


def call(
    function: Callable[..., Any],
    *arguments: Any,
    caller: bool = False,
    active: Callable[[], bool] | None = None,
) -> Any:
    """Calls a function of the program from a thread of the core."""
    if active is not None and not active():
        raise concurrent.futures.CancelledError
    loop: asyncio.AbstractEventLoop | None = getattr(_local, "loop", None)
    if loop is None:
        result = function(*arguments)
        if inspect.isawaitable(result):
            if inspect.iscoroutine(result):
                result.close()
            raise TypeError("the sync API cannot call an async function: use AsyncAdaptor")
        return result
    if caller:
        return _on_loop(loop, function, arguments)
    result = function(*arguments)
    if inspect.isawaitable(result):
        value, error = _wait(loop, asyncio.run_coroutine_threadsafe(_await(result), loop), active)
        if error is not None:
            raise error
        return value
    return result


async def _await(awaitable: Any) -> tuple[Any, BaseException | None]:
    # The asyncio bridge copies some exception types when it completes a
    # concurrent future. Return the callback's exception as data instead.
    try:
        return await awaitable, None
    except asyncio.CancelledError:
        raise
    except BaseException as error:  # noqa: BLE001 - repeat it on the caller's thread
        return None, error


def _on_loop(
    loop: asyncio.AbstractEventLoop, function: Callable[..., Any], arguments: tuple[Any, ...]
) -> Any:
    done: concurrent.futures.Future[Any] = concurrent.futures.Future()

    def run() -> None:
        try:
            result = function(*arguments)
        except BaseException as error:  # noqa: BLE001 - the thread of the core raises it again
            done.set_exception(error)
            return
        if not inspect.isawaitable(result):
            done.set_result(result)
            return
        task = asyncio.ensure_future(result)

        def finished(task: asyncio.Future[Any]) -> None:
            if task.cancelled():
                done.set_exception(concurrent.futures.CancelledError())
            elif task.exception() is not None:
                done.set_exception(task.exception())  # type: ignore[arg-type]
            else:
                done.set_result(task.result())

        task.add_done_callback(finished)

    loop.call_soon_threadsafe(run)
    return _wait(loop, done)


def _wait(
    loop: asyncio.AbstractEventLoop,
    done: concurrent.futures.Future[Any],
    active: Callable[[], bool] | None = None,
) -> Any:
    # A loop that closes never runs the call, so the thread of the core stops waiting.
    while True:
        if active is not None and not active():
            done.cancel()
            raise concurrent.futures.CancelledError
        try:
            return done.result(timeout=_TICK)
        except concurrent.futures.TimeoutError:
            if done.done():
                return done.result()
            if loop.is_closed():
                done.cancel()
                raise RuntimeError("the event loop of the call closed") from None
