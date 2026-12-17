# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""A simulated device for tests and examples.

``FixtureDevice`` answers iControl REST, including transactions, and tmsh ``list``. Give it to
``Profile.rest`` directly, or call its ``send`` from a driver of your own.
"""

from bigip_control._native import FixtureDevice

__all__ = ["FixtureDevice"]
