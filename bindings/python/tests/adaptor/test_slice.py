# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import hashlib
import io
import json
import tarfile
import tempfile
import unittest
from ipaddress import IPv4Address, IPv6Address
from pathlib import Path

from bigip_control import ArchiveDriver, Connection
from bigip_control import (
    Endpoint,
    FixtureRollout,
    Graph,
    Pool,
    PoolMonitorMode,
    RolloutMode,
    UnresolvedReferenceError,
)

from bigip_control import adaptor
from bigip_control.model import ObjectPath

SCF = """\
ltm pool /Common/App/shared {
    members {
        /Common/App/192.0.2.20:8443 { }
        /Common/App/2001:db8::21%7.8443 { }
    }
}
ltm rule /Common/App/select {
    when CLIENT_ACCEPTED { pool /Common/App/shared }
}
ltm virtual /Common/App/vs {
    destination /Common/App/[2001:db8::10%0]:any
    pool /Common/App/shared
    rules { /Common/App/select }
}
ltm virtual /Common/missing {
    destination /Common/192.0.2.4
    pool /Common/not-in-snapshot
}
ltm virtual /Common/unset {
    destination /Common/192.0.2.5
}
"""


class AdaptorTests(unittest.TestCase):
    def test_parse_monitor_policy(self) -> None:
        policy = adaptor.parse_monitor_policy("min 1 of { /Common/Checkout/tcp /Common/https }")
        self.assertEqual(policy.mode, "at_least")
        self.assertEqual(policy.minimum, 1)
        self.assertEqual(policy.monitors, ("/Common/Checkout/tcp", "/Common/https"))
        inherited = adaptor.parse_monitor_policy("default")
        self.assertEqual(inherited.mode, "inherit")
        self.assertIsNone(inherited.minimum)
        self.assertEqual(inherited.monitors, ())

    def test_scf_driver_projects_a_native_endpoint_and_preserves_unknown(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "snapshot.scf"
            path.write_text(SCF)
            client = adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path)), authority="east")
            vs = adaptor.ObjectId("east", "ltm/virtual", "/Common/App/vs")
            observed = client.observe(vs, fields=("destination", "pool", "rule_paths"))
            self.assertEqual(observed.state, adaptor.ObservationState.PRESENT)
            self.assertEqual(observed.destination.address, IPv6Address("2001:db8::10"))
            self.assertEqual(observed.destination.route_domain, 0)
            self.assertEqual(observed.value["pool"], "/Common/App/shared")
            self.assertEqual(observed.value["rule_paths"], ["/Common/App/select"])
            self.assertFalse(observed.restorable)
            self.assertEqual(
                client.observe(vs, fields=("unsupported",)).state,
                adaptor.ObservationState.UNKNOWN,
            )
            with self.assertRaises(adaptor.DriverError) as raised:
                adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path.with_name("missing.scf"))))
            self.assertIsNone(raised.exception.classification)


    def test_virtual_properties_and_linked_objects_use_the_adaptor(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "snapshot.scf"
            path.write_text(SCF)
            client = adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path)), authority="east")
            virtual = client.virtual_server("/Common/App/vs")
            self.assertEqual(virtual.id.authority, "east")
            self.assertEqual(virtual.destination.address, IPv6Address("2001:db8::10"))
            self.assertEqual(virtual.pool.path, "/Common/App/shared")
            member = virtual.pool.members[1]
            self.assertEqual(member.endpoint.address, IPv6Address("2001:db8::21"))
            self.assertEqual(member.endpoint.route_domain, 7)
            self.assertIn("CLIENT_ACCEPTED", virtual.rules[0].source)
            self.assertIsNone(client.virtual_server("/Common/unset").pool)
            with self.assertRaises(adaptor.ProjectionUnavailableError):
                client.virtual_server("/Common/missing").pool.members
            with self.assertRaises(ValueError):
                client.virtual_server("relative")


    def test_native_paths_members_and_route_domain(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "snapshot.scf"
            path.write_text(SCF)
            client = adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path)), authority="east")
            virtual = client.virtual_server("/Common/App/vs")
            self.assertEqual(virtual.folder.segments, ("App",))
            self.assertEqual(virtual.partition.root, "/Common")
            self.assertEqual(client.resolve(virtual.id), virtual)
            self.assertEqual(virtual.destination.partition, "Common")
            self.assertEqual(virtual.destination.folder.parent, "/Common")
            self.assertEqual(virtual.destination.ip, IPv6Address("2001:db8::10"))
            self.assertIn("%0", virtual.destination.to_wire())
            self.assertEqual(str(Endpoint.parse("[2001:db8::10%0]:any")), "[2001:db8::10%0]:any")
            self.assertEqual(virtual.pool_link.parent_prop, "pool")
            pool = virtual.pool
            self.assertEqual(virtual.pool_link.target, pool)
            member = pool.members[1]
            self.assertEqual(member.parent, pool)
            self.assertEqual(member.endpoint.route_domain, 7)
            self.assertEqual(pool.destinations[1].address, IPv6Address("2001:db8::21"))
            self.assertEqual(Endpoint.parse("backend.example.net").hostname, "backend.example.net")

    def test_dns_pool_links_are_bound_objects(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "snapshot.scf"
            path.write_text("""
gtm pool a /Common/checkout-a {
    members { /Common/east:/Common/checkout { } }
}
gtm wideip a /Common/checkout.example.net {
    pools { /Common/checkout-a { order 0 } }
}
""")
            client = adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path)), authority="dns")
            wide_ip = client.wide_ip("/Common/checkout.example.net")
            self.assertEqual(wide_ip.record_type, "A")
            self.assertEqual(wide_ip.pools[0].path, "/Common/checkout-a")
            self.assertEqual(wide_ip.pools[0].member_names, ("/Common/east:/Common/checkout",))
            with self.assertRaises(TypeError):
                _ = client.rest


class GraphTests(unittest.TestCase):
    def test_graph_warns_that_it_goes_away(self):
        with self.assertWarnsRegex(DeprecationWarning, "Graph goes away"):
            Graph.from_scf(SCF)

    def test_native_addresses_and_pool_reference_sources(self):
        graph = Graph.from_scf(SCF, authority="east")
        vs = graph.virtual_server("/Common/App/vs")
        self.assertEqual(vs.destination.address, IPv6Address("2001:db8::10"))
        self.assertEqual(vs.destination.route_domain, 0)
        self.assertEqual(vs.destination.port, 0)
        self.assertEqual(vs.destination.port_spelling, "any")
        self.assertEqual(vs.destination.folder, "/Common/App")
        self.assertIsInstance(vs.pool, Pool)
        self.assertEqual(vs.pool.members[0].endpoint.address, IPv4Address("192.0.2.20"))
        self.assertEqual(
            vs.pool.members[1].endpoint.address, IPv6Address("2001:db8::21")
        )
        self.assertEqual(vs.pool.members[1].endpoint.route_domain, 7)
        self.assertEqual(vs.pool.members[1].endpoint.port, 8443)
        self.assertEqual(
            [pool.path for pool in graph.pools(vs)], ["/Common/App/shared"]
        )
        self.assertEqual(
            [
                (link.parent.path, link.parent_prop, link.target.path)
                for link in graph.pool_links(vs)
            ],
            [
                ("/Common/App/vs", "pool", "/Common/App/shared"),
                ("/Common/App/select", "source", "/Common/App/shared"),
            ],
        )
        self.assertEqual(graph.pool_link(vs).parent.authority, "east")

    def test_monitor_quorum_keeps_the_threshold_and_qualified_paths(self):
        graph = Graph.from_scf(
            SCF.replace(
                "ltm pool /Common/App/shared {",
                "ltm pool /Common/App/shared {\n"
                "    monitor min 1 of { /Common/tcp /Common/App/https }",
            )
        )
        monitor = graph.virtual_server("/Common/App/vs").pool.monitor_policy
        self.assertEqual(monitor.mode, PoolMonitorMode.AtLeast)
        self.assertEqual(monitor.minimum, 1)
        self.assertEqual(monitor.monitor_paths, ["/Common/tcp", "/Common/App/https"])
        original = Graph.from_scf(SCF).virtual_server("/Common/App/vs")
        self.assertIsNone(original.pool.monitor_policy)

    def test_unresolved_unset_and_cross_snapshot_links(self):
        graph = Graph.from_scf(SCF)
        missing = graph.virtual_server("/Common/missing")
        self.assertEqual(missing.destination.address, IPv4Address("192.0.2.4"))
        self.assertIsNone(missing.destination.route_domain)
        self.assertIsNone(missing.destination.port)
        with self.assertRaises(UnresolvedReferenceError):
            _ = missing.pool
        link = graph.pool_link(missing)
        self.assertEqual(link.reference, "/Common/not-in-snapshot")
        self.assertIsNone(link.target)
        self.assertIsNone(graph.virtual_server("/Common/unset").pool)
        with self.assertRaisesRegex(ValueError, "another graph snapshot"):
            Graph.from_scf(SCF).pool_links(missing)

    def test_graph_opens_local_formats_and_resolves_links_between_members(self):
        virtual = "ltm virtual /Tenant/App/vs {\n pool /Tenant/App/pool\n}\n"
        pool = "ltm pool /Tenant/App/pool {\n members { 192.0.2.21:443 { } }\n}\n"
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            scf = directory / "fixture.scf"
            scf.write_text(virtual + pool, encoding="utf-8")
            self.assertEqual(
                Graph.from_archive(scf, format="scf")
                .virtual_server("/Tenant/App/vs")
                .pool.path,
                "/Tenant/App/pool",
            )
            for archive_format in ("ucs", "qkview"):
                with self.subTest(format=archive_format):
                    archive = directory / f"fixture.{archive_format}"
                    with tarfile.open(archive, "w:gz") as package:
                        for path, text in (
                            ("config/bigip.conf", virtual),
                            ("config/partitions/Tenant/bigip.conf", pool),
                        ):
                            content = text.encode("utf-8")
                            member = tarfile.TarInfo(path)
                            member.size = len(content)
                            package.addfile(member, io.BytesIO(content))
                    graph = Graph.from_archive(archive, format=archive_format)
                    driver = ArchiveDriver(Connection.file(archive), format=archive_format)
                    client = adaptor.Adaptor(driver=driver)
                    identity = adaptor.ObjectId("default", "ltm/virtual", "/Tenant/App/vs")
                    observation = client.observe(identity, fields=("pool",))
                    self.assertEqual(observation.state, adaptor.ObservationState.PRESENT)
                    self.assertEqual(observation.value, {"pool": "/Tenant/App/pool"})
                    self.assertEqual(
                        graph.archive_sha256,
                        hashlib.sha256(archive.read_bytes()).hexdigest(),
                    )
                    self.assertEqual(
                        graph.archive_members,
                        ["config/bigip.conf", "config/partitions/Tenant/bigip.conf"],
                    )
                    pool_view = graph.virtual_server("/Tenant/App/vs").pool
                    self.assertEqual(
                        pool_view.members[0].endpoint.address, IPv4Address("192.0.2.21")
                    )


def fixture_rollout(*, canary=False):
    root = Path(__file__).resolve().parents[4]
    manifest = json.loads(
        (root / "fixtures/estate/checkout-two-site-release.json").read_text(
            encoding="utf-8"
        )
    )
    if not canary:
        manifest["rollout"] = {"strategy": "blue_green"}
    return FixtureRollout.from_json(json.dumps(manifest))


class RolloutTests(unittest.TestCase):
    def test_promotion_and_explicit_rollback(self):
        rollout = fixture_rollout()
        self.assertEqual(rollout.weights("east").blue, 10_000)
        promoted = rollout.apply()
        self.assertEqual(promoted.mode, RolloutMode.Complete)
        self.assertIsNone(promoted.failure)
        self.assertEqual(rollout.weights("east").green, 10_000)
        self.assertEqual(rollout.weights("west").green, 10_000)
        listener = rollout.writes[0].object
        self.assertIsInstance(listener.path, ObjectPath)
        self.assertEqual(listener.path.folder, "/Common")
        self.assertEqual(listener.partition, "Common")
        self.assertEqual(listener.name, "/Common/checkout")
        self.assertEqual(listener.kind, "ltm/virtual")

        restored = rollout.rollback()
        self.assertEqual(restored.mode, RolloutMode.RolledBack)
        self.assertEqual(restored.pending, [])
        self.assertEqual(rollout.weights("east").blue, 10_000)
        self.assertEqual(rollout.weights("west").blue, 10_000)
        self.assertEqual(
            [(row.object.authority, row.restoring) for row in rollout.writes],
            [("east", False), ("west", False), ("west", True), ("east", True)],
        )

    def test_failed_canary_promotion_restores_the_verified_canary(self):
        rollout = fixture_rollout(canary=True)
        self.assertEqual(rollout.stage_count, 2)
        self.assertEqual(rollout.apply().mode, RolloutMode.Complete)
        self.assertEqual(rollout.current_stage, 1)
        self.assertEqual(rollout.weights("east").green, 500)
        self.assertEqual(rollout.weights("west").green, 0)
        failed = rollout.apply(reject_site="west")
        self.assertEqual(rollout.current_stage, 2)
        self.assertEqual(failed.mode, RolloutMode.RolledBack)
        self.assertEqual(failed.pending, [])
        self.assertEqual(rollout.weights("east").green, 500)
        self.assertEqual(rollout.weights("west").green, 0)

    def test_failed_verification_restores_both_applied_sites(self):
        rollout = fixture_rollout()
        restored = rollout.apply(fail_verification_site="west")
        self.assertEqual(restored.mode, RolloutMode.RolledBack)
        self.assertIn("fixture could not verify the site", restored.failure)
        self.assertEqual(restored.pending, [])
        self.assertEqual(rollout.weights("east").blue, 10_000)
        self.assertEqual(rollout.weights("west").blue, 10_000)
        self.assertEqual(
            [
                (row.object.authority, row.restoring, row.applied)
                for row in rollout.writes
            ],
            [
                ("east", False, True),
                ("west", False, True),
                ("west", True, True),
                ("east", True, True),
            ],
        )

    def test_west_rejection_restores_the_earlier_east_write(self):
        rollout = fixture_rollout()
        restored = rollout.apply(reject_site="west")
        self.assertEqual(restored.mode, RolloutMode.RolledBack)
        self.assertIn("fixture rejected the site promotion", restored.failure)
        self.assertEqual(restored.pending, [])
        self.assertEqual(rollout.weights("east").blue, 10_000)
        self.assertEqual(rollout.weights("west").blue, 10_000)
        self.assertEqual(
            [
                (row.object.authority, row.restoring, row.applied)
                for row in rollout.writes
            ],
            [
                ("east", False, True),
                ("west", False, False),
                ("east", True, True),
            ],
        )


class DeprecatedNamesTest(unittest.TestCase):
    """The older names work for one minor version, with a warning that names the new call."""

    def test_the_older_adaptor_and_its_tmsh_call_warn(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "east.scf"
            path.write_text("ltm pool /Common/p { }\n")
            with self.assertWarnsRegex(DeprecationWarning, r"Adaptor\.open"):
                client = adaptor.Adaptor(driver=ArchiveDriver(Connection.file(path)), authority="east")
            self.assertEqual(client.pool("/Common/p").path, "/Common/p")
