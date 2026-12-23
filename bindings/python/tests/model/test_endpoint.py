# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Equality and hash of an endpoint, also of one that a device gave."""

from __future__ import annotations

import unittest

from bigip_control import Adaptor, Connection, Endpoint, RestDriver
from bigip_control.transport.fixture import FixtureDevice


class EndpointTest(unittest.TestCase):
    def test_the_spelling_does_not_count(self) -> None:
        for one, other in [
            ("/Common/10.0.0.1%5:443", "/Common/10.0.0.1%5:443"),
            ("192.0.2.1:any", "192.0.2.1:0"),
            ("[2001:db8:0::1]:443", "2001:db8::1.443"),
        ]:
            with self.subTest(one=one):
                self.assertEqual(Endpoint.parse(one), Endpoint.parse(other))
                self.assertEqual(len({Endpoint.parse(one), Endpoint.parse(other)}), 1)

    def test_each_part_counts(self) -> None:
        texts = ["10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1",
                 "10.0.0.2:443", "/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443"]
        self.assertEqual(len({Endpoint.parse(text) for text in texts}), len(texts))
        self.assertNotEqual(Endpoint.parse("10.0.0.1:443"), "10.0.0.1:443")

    def test_the_device_gives_the_same_endpoint_as_the_text(self) -> None:
        lab = FixtureDevice.with_pool("/P/checkout", [("/P/web1:8443", 1)])
        lab.add_listener("/P/web", "192.0.2.10:443")
        device = Adaptor.open({"edge": RestDriver(Connection.exchange(lab))}).device("edge")
        web = device.key("ltm/virtual", "/P/web")
        found = device.load(keys=[web]).get(web)
        assert found is not None
        loaded = found.field("destination").value
        self.assertIn(Endpoint.parse(str(loaded)), {Endpoint.parse("192.0.2.10:443")})


if __name__ == "__main__":
    unittest.main()
