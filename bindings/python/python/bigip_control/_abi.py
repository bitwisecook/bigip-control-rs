# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Refuses a native module that is not from the release of this package."""

from bigip_control import _native

# The version of the ABI in bindings/c/bigip/call.h.
_ABI_VERSION = 1

_found = getattr(_native, "ABI_VERSION", "none")
if _found != _ABI_VERSION:
    raise ImportError(
        f"bigip.abi.version: the native module of bigip_control has version {_found} of the ABI, "
        f"and the package needs version {_ABI_VERSION}: install both from the same release"
    )
