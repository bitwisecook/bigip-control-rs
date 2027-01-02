# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The vertical slice from Python: a pool member ratio edit through the one write path."""

import asyncio
import json
import os
import tempfile
import unittest
from ipaddress import IPv6Address
from collections.abc import Sequence
from pathlib import Path

from bigip_control import (
    Adaptor,
    AsyncAdaptor,
    Device,
    Key,
    Transaction,
    BigipError,
    ConflictError,
    FieldState,
    InDoubtError,
    ObjectStatus,
    Observation,
    Place,
    ArchiveDriver,
    Connection,
    RestDriver,
    TmshDriver,
    TmuiDriver,
    Providers,
    StaleError,
    pool,
)
from bigip_control.errors import CancelledError, DeniedError, UnsupportedError
import bigip_control
from bigip_control import adaptor as managed, baseline, transport
from bigip_control.transport import Request
from bigip_control.driver import CachedDriver, ListDriver
from bigip_control.driver.rest import Response
from bigip_control.model.ltm import Pool
from bigip_control.secret import SecretToken
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


# What the device shows for a pool with no option set.
POOL_OPTIONS = {
    "allow-nat": "yes",
    "allow-snat": "yes",
    "ignore-persisted-weight": "disabled",
    "ip-tos-to-client": "pass-through",
    "ip-tos-to-server": "pass-through",
    "link-qos-to-client": "pass-through",
    "link-qos-to-server": "pass-through",
    "min-active-members": 0,
    "min-up-members": 0,
    "min-up-members-action": "failover",
    "min-up-members-checking": "disabled",
    "queue-depth-limit": 0,
    "queue-on-connection-limit": "disabled",
    "queue-time-limit": 0,
    "reselect-tries": 0,
    "service-down-action": "none",
    "slow-ramp-time": 10,
}


class Inventory:
    """A source of the customer. It gives the pool from the fixture as canonical observations."""

    name = "inventory"

    def __init__(self, device: FixtureDevice, complete: bool = True) -> None:
        self.device = device
        self.complete = complete

    def observe(self, keys: Sequence[Key]) -> list[Observation]:
        out = []
        for key in keys:
            members = self.device.members(key.name or "")
            if not members:
                out.append(Observation(key, source=self.name, presence="absent"))
                continue
            revision = max([self.device.generation(key.name or "") or 0] + [m[3] for m in members])
            observation = Observation(key, source=self.name, revision=revision, complete=self.complete)
            if self.complete:
                # The inventory keeps every field of the catalogue, as the device has it.
                for name, value in POOL_OPTIONS.items():
                    observation.set(name, FieldState.explicit(value))
                observation.set("autoscale-group-id", FieldState.unset())
                observation.set("gateway-failsafe-device", FieldState.unset())
                observation.set("description", FieldState.unset())
                observation.set("load-balancing-mode", FieldState.explicit("round-robin"))
                # The member list is a fact: the names of the members.
                observation.set("members", FieldState.explicit([m[0] for m in members]))
                observation.set("monitor", FieldState.unset())
                for name, ratio, session, _ in members:
                    part = Observation(
                        key.part("ltm/pool/members", name), source=self.name, revision=revision
                    )
                    node = name.rsplit(":", 1)[0]
                    part.set("connection-limit", FieldState.explicit(0))
                    part.set("rate-limit", FieldState.explicit("disabled"))
                    part.set("address", FieldState.opaque(node.rsplit("/", 1)[-1]))
                    part.set("description", FieldState.unset())
                    part.set("fqdn", FieldState.explicit("none"))
                    part.set("fqdn-autopopulate", FieldState.explicit("disabled"))
                    part.set("monitor", FieldState.explicit("default"))
                    part.set("node", FieldState.explicit(node))
                    part.set("priority-group", FieldState.explicit(0))
                    part.set("ratio", FieldState.explicit(ratio))
                    part.set("session", FieldState.explicit(session))
                    observation.add_part(part)
            out.append(observation)
        return out


class Driver(transport.Exchange):
    """A driver of the program. It sends each request to the fixture."""

    def __init__(self, device: FixtureDevice) -> None:
        self.device = device
        self.sent = 0

    def send(self, request: Request) -> Response:
        self.sent += 1
        return self.device.send(request)


def edit(device: Device, request_id: str | None = None, ratio: int = 5, member: str = "web1:8443") -> Transaction:
    tx = device.transaction(request_id=request_id)
    tx.edit(pool(POOL)).members[member].ratio = ratio
    return tx


class AdaptorTest(unittest.TestCase):
    def test_adaptor_namespace_preserves_types_and_call_forms(self) -> None:
        for name in managed.__all__:
            with self.subTest(name=name):
                self.assertIs(getattr(managed, name), getattr(bigip_control, name))

        wire = fixture()
        drivers = {"east": RestDriver(Connection.exchange(wire))}
        with managed.Adaptor.open(drivers) as control:
            device = control.device("east")
            self.assertIs(type(device), managed.Device)
            self.assertIs(type(device.load(keys=[pool(POOL)])), managed.View)
            draft = device.transaction("blocking")
            self.assertIs(type(draft), managed.Transaction)
            self.assertIsNone(draft.run)

        async def read_async() -> None:
            async with managed.AsyncAdaptor.open(drivers) as control:
                device = control.device("east")
                self.assertIs(type(device), managed.AsyncDevice)
                self.assertIs(type(await device.load(keys=[pool(POOL)])), managed.View)
                draft = device.transaction("async")
                self.assertIs(type(draft), managed.AsyncTransaction)
                self.assertIsNone(draft.run)

        asyncio.run(read_async())
        self.assertEqual(wire.commits, 0)
        self.assertEqual({method for method, _ in wire.log}, {"GET"})

    def test_statistics_keep_exact_counts_and_diagnostics_in_both_facades(self) -> None:
        kind, name = "ltm/virtual", "/P/service"

        class StatisticsExchange(transport.Exchange):
            def send(self, request: Request) -> Response:
                if request.target == "/mgmt/tm/ltm/virtual/stats":
                    payload = {"entries": {
                        "present": {"nestedStats": {"entries": {
                            "tmName": {"description": name},
                            "clientside.pktsIn": {"value": 9007199254740993},
                            "clientside.pktsOut": {"description": "bad"},
                        }}},
                        "absent": {"nestedStats": {"entries": {
                            "tmName": {"description": "/P/unseen"},
                        }}},
                    }}
                else:
                    assert request.target == "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true"
                    payload = {"fullPath": name, "generation": 9, "description": "configuration"}
                return Response(200, (), json.dumps(payload).encode())

        drivers = {"east-a": RestDriver(Connection.exchange(StatisticsExchange()))}

        def check(facet, key, view) -> None:
            self.assertTrue(facet.view.same_facts(view))
            sample, = facet.samples(key)
            self.assertEqual(sample.object, key)
            self.assertEqual(sample.source, "rest")
            self.assertEqual(sample.values[f"{kind}#clientside.pkts-in"], 9007199254740993)
            self.assertIsNone(sample.time_unix_ns)
            self.assertIsNone(sample.epoch)
            missing, = facet.unjoined
            self.assertEqual(missing.keys["tmName"], "/P/unseen")
            refused, = facet.refused
            self.assertEqual(refused.statistic, f"{kind}#clientside.pkts-out")
            self.assertEqual(refused.text, "bad")

        adaptor = Adaptor.open(drivers)
        device = adaptor.device("east-a")
        key = device.key(kind, name)
        view = device.load(keys=[key])
        check(device.statistics(view, kind), key, view)

        async def check_async() -> None:
            async with AsyncAdaptor.open(drivers) as adaptor:
                device = adaptor.device("east-a")
                view = await device.load(keys=[key])
                check(await device.statistics(view, kind), key, view)

        asyncio.run(check_async())

    def test_first_contact_reports_expiration_in_both_facades(self) -> None:
        class BootstrapExchange(transport.Exchange):
            verifies_tls = True

            def send(self, request: Request) -> Response:
                assert request.method == "GET"
                assert request.target == "/mgmt/tm/sys/version"
                assert "Authorization" in dict(request.headers)
                assert "Authorization" not in repr(request)
                return Response(401, (), json.dumps({
                    "code": 401,
                    "message": "Authentication failed: Password expired. "
                               "Update password via /mgmt/shared/authz/users.",
                }).encode())

        connection = Connection.exchange(BootstrapExchange()).with_account("admin")
        drivers = {"east-a": RestDriver(connection)}
        providers = Providers(secrets=lambda lookup: "dummy-password" if lookup.location == "bootstrap" else None)
        current = SecretToken("bootstrap")
        adaptor = Adaptor.open(drivers, providers)
        self.assertEqual(adaptor.device("east-a").first_contact(current, timeout=2), ("expired", 401))
        old = SecretToken("bootstrap", version="v1")
        replacement = SecretToken("replacement", version="v2")
        draft = adaptor.device("east-a").first_contact_password(old, replacement, "rotate")
        self.assertTrue(draft.preview().is_ready())
        self.assertEqual(len(draft.preview().irreversible), 1)

        async def check() -> None:
            async with AsyncAdaptor.open(drivers, providers) as adaptor:
                self.assertEqual(await adaptor.device("east-a").first_contact(current), ("expired", 401))
                draft = adaptor.device("east-a").first_contact_password(old, replacement, "rotate-async")
                self.assertTrue(draft.preview().is_ready())

        asyncio.run(check())

    def test_license_status_projects_reported_fields_in_both_facades(self) -> None:
        class LicenseExchange(transport.Exchange):
            verifies_tls = True

            def send(self, request: Request) -> Response:
                assert (request.method, request.target) == ("GET", "/mgmt/tm/sys/license")
                entries = {
                    "licensedVersion": {"description": "21.1.0"},
                    "licenseEndDate": {"description": "2027/01/06"},
                    "registrationKey": {"description": "fixture-registration"},
                }
                return Response(200, (), json.dumps({"entries": {
                    "https://localhost/mgmt/tm/sys/license/0": {"nestedStats": {"entries": entries}},
                }}).encode())

        def check(report):
            self.assertEqual(report.licensed_version, "21.1.0")
            self.assertEqual(report.license_end_date, "2027/01/06")
            self.assertIsNone(report.platform_id)
            self.assertIsNone(report.service_check_date)
            self.assertFalse(hasattr(report, "registration_key"))

        drivers = {"edge": RestDriver(Connection.exchange(LicenseExchange()))}
        with Adaptor.open(drivers) as adaptor:
            check(adaptor.device("edge").license_status(timeout=2))

        async def check_async():
            async with AsyncAdaptor.open(drivers) as adaptor:
                check(await adaptor.device("edge").license_status())

        asyncio.run(check_async())

    def test_network_settings_and_draft_in_both_facades(self) -> None:
        class NetworkExchange(transport.Exchange):
            verifies_tls = True

            def send(self, request: Request) -> Response:
                assert (request.method, request.target) == ("POST", "/mgmt/tm/util/bash")
                arguments = json.loads(request.content)["utilCmdArgs"]
                assert "list /sys dns all-properties" in arguments
                return Response(200, (), json.dumps({
                    "kind": "tm:util:bash:runstate",
                    "commandResult": "sys dns {\n name-servers none\n search { old.example }\n}\n\n__bigip_shell_status=0\n",
                }).encode())

        connection = Connection.shell_over_rest(Connection.exchange(NetworkExchange()))
        drivers = {"edge": TmshDriver(connection)}
        change = baseline.DnsSettings(search=())
        with Adaptor.open(drivers) as adaptor:
            device = adaptor.device("edge")
            self.assertEqual(device.network_settings("dns").name_servers, ())
            with self.assertRaises(TypeError):
                device.network_baseline({"service": "dns", "search": []})
            tx = device.network_baseline(change)
            tx.load()
            self.assertEqual(tx.preview().as_dict()["units"][0]["footprint"], ["device.management.dns.search"])

        async def check_async():
            async with AsyncAdaptor.open(drivers) as adaptor:
                device = adaptor.device("edge")
                self.assertEqual((await device.network_settings("dns")).search, ("old.example",))
                tx = device.network_baseline(change)
                await tx.load()
                self.assertEqual(tx.preview().blockers, [])

        asyncio.run(check_async())

    def test_scoped_persistence_count_uses_its_native_driver_in_both_facades(self) -> None:
        class PersistenceExchange(transport.Exchange):
            verifies_tls = True
            complete = True
            reads = 0

            def send(self, request: Request) -> Response:
                assert (request.method, request.target) == ("POST", "/mgmt/tm/util/bash")
                arguments = json.loads(request.content)["utilCmdArgs"]
                if "show sys version" in arguments:
                    output = "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
                elif "list /cm device recursive self-device base-mac" in arguments:
                    output = "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:01\n}\n"
                else:
                    assert "show ltm persistence persist-records pool /Tenant/web node-addr 2001:db8::1%12 node-port 8443" in arguments
                    self.reads += 1
                    output = "Sys::Persistent Connections\n"
                    if self.complete:
                        output += "Total records returned: 0\n"
                return Response(200, (), json.dumps({
                    "kind": "tm:util:bash:runstate",
                    "commandResult": output + "\n__bigip_shell_status=0\n",
                }).encode())

        exchange = PersistenceExchange()
        drivers = {"edge": TmshDriver(Connection.shell_over_rest(Connection.exchange(exchange)))}
        ip = IPv6Address("2001:db8::1")
        query = bigip_control.PersistenceQuery.pool_member("/Tenant/web", ip, 8443, route_domain=12)
        self.assertEqual((query.by, query.ip, query.route_domain, query.port), ("pool_member", ip, 12, 8443))
        with self.assertRaises(ValueError):
            bigip_control.PersistenceQuery.client(IPv6Address("2001:db8::1%12"))
        with Adaptor.open(drivers) as adaptor:
            count = adaptor.device("edge").persistence_count(query, timeout=2)
            self.assertEqual((count.records, count.query, count.member), (0, query, "baseMac:02:00:00:00:00:01"))
            self.assertEqual(count.read_started_at.utcoffset().total_seconds(), 0)
            exchange.complete = False
            with self.assertRaises(BigipError) as incomplete:
                adaptor.device("edge").persistence_count(query)
            self.assertEqual(incomplete.exception.code, "bigip.persistence.reply")

        async def check_async() -> None:
            exchange.complete = True
            async with AsyncAdaptor.open(drivers) as adaptor:
                count = await adaptor.device("edge").persistence_count(query)
                self.assertEqual((count.records, count.version, count.build), (0, "21.1.0.4", "0.0.3"))

        asyncio.run(check_async())
        self.assertEqual(exchange.reads, 3)

    def test_software_inventory_and_draft_in_both_facades(self) -> None:
        image = "BIGIP-21.1.0.4.0.0.3.iso"

        class SoftwareExchange(transport.Exchange):
            def send(self, request: Request) -> Response:
                assert (request.method, request.target) == ("POST", "/mgmt/tm/util/bash")
                arguments = json.loads(request.content)["utilCmdArgs"]
                if "list /sys software image" in arguments:
                    output = f"sys software image {image} {{\n build 0.0.3\n product BIG-IP\n verified yes\n version 21.1.0.4\n}}\n"
                else:
                    assert "show /sys software status field-fmt" in arguments
                    output = (
                        "sys software status HD1.1 {\n active yes\n build 0.0.3\n product BIG-IP\n status complete\n version 21.1.0.4\n volume HD1.1\n}\n"
                        "sys software status HD1.2 {\n active no\n build none\n product none\n status complete\n version none\n volume HD1.2\n}\n"
                    )
                return Response(200, (), json.dumps({
                    "kind": "tm:util:bash:runstate",
                    "commandResult": output + "\n__bigip_shell_status=0\n",
                }).encode())

        connection = Connection.shell_over_rest(Connection.exchange(SoftwareExchange()))
        drivers = {"edge": TmshDriver(connection)}
        digest = "0123456789abcdef" * 4
        with Adaptor.open(drivers) as adaptor:
            device = adaptor.device("edge")
            self.assertEqual(device.software_inventory().images[0].name, image)
            tx = device.software_install(image, digest, "HD1.2")
            tx.load()
            self.assertEqual(tx.preview().blockers, [])

        async def check_async():
            async with AsyncAdaptor.open(drivers) as adaptor:
                device = adaptor.device("edge")
                inventory = await device.software_inventory()
                self.assertIs(inventory.volumes[1].active, False)
                self.assertEqual(inventory.images[0].release, baseline.SoftwareRelease("BIG-IP", "21.1.0.4", "0.0.3"))
                self.assertIsNone(inventory.volumes[1].release)
                tx = device.software_install(image, digest, "HD1.2")
                await tx.load()
                self.assertEqual(tx.preview().blockers, [])

        asyncio.run(check_async())

    def test_baseline_readiness_preserves_unknown_flags_in_both_facades(self) -> None:
        class ReadinessExchange(transport.Exchange):
            def send(self, request: Request) -> Response:
                assert request.method == "GET"
                if request.target == "/mgmt/tm/sys/mcp-state":
                    fields = {"phase": {"description": "running"}}
                else:
                    assert request.target == "/mgmt/tm/sys/ready"
                    fields = {
                        "configReady": {"description": "yes"},
                        "licenseReady": {"description": "no"},
                    }
                payload = {"entries": {
                    f"https://localhost{request.target}/0": {"nestedStats": {"entries": fields}}
                }}
                return Response(200, (), json.dumps(payload).encode())

        drivers = {"east-a": RestDriver(Connection.exchange(ReadinessExchange()))}

        def check(report) -> None:
            self.assertEqual(report.mcp_phase, "running")
            self.assertIs(report.config, True)
            self.assertIs(report.license, False)
            self.assertIsNone(report.provision)
            self.assertTrue(report.configuration_ready)

        adaptor = Adaptor.open(drivers)
        check(adaptor.device("east-a").baseline_readiness(timeout=2))

        async def check_async() -> None:
            async with AsyncAdaptor.open(drivers) as adaptor:
                check(await adaptor.device("east-a").baseline_readiness())

        asyncio.run(check_async())

    def test_declared_deployment_and_retirement_commit_through_the_journal_in_both_facades(self) -> None:
        collection = "/mgmt/shared/declarative/app-service"
        application = collection + "/~P~shop"

        class DeclaredExchange(transport.Exchange):
            verifies_tls = True
            posts = 0
            deletes = 0

            def send(self, request: Request) -> Response:
                route = (request.method, request.target)
                if route == ("GET", "/mgmt/tm/sys/version"):
                    return Response(200, (), json.dumps({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"},
                        "Build": {"description": "0.0.3"},
                    }}}}}).encode())
                if route == ("GET", "/mgmt/tm/cm/device"):
                    return Response(200, (), b'{"items":[{"selfDevice":true,"machineId":"fixture"}]}')
                if route == ("GET", "/mgmt/tm/sys/folder/~P"):
                    return Response(200, (), b'{"fullPath":"/P"}')
                if request.target.startswith("/mgmt/tm/sys/folder/~Common~appsvcs"):
                    return Response(404, (), b'{"code":404}')  # The device has no AS3.
                if route == ("GET", collection):
                    names = [{"name": "shop", "partition": "P"}] if self.posts and not self.deletes else []
                    return Response(200, (), json.dumps(names).encode())
                if route == ("DELETE", application):
                    assert self.posts == 1 and self.deletes == 0
                    assert request.content == b""
                    self.deletes += 1
                    return Response(200, (), b"{}")
                if route == ("GET", application):
                    if not self.posts or self.deletes:
                        return Response(404, (), b'{"code":404}')
                    return Response(200, (), json.dumps({
                        "partition": "P", "name": "/P/shop", "resources": [
                            {"kind": "tm:ltm:pool", "properties": {"name": "web", "fullPath": "/P/shop/web"}},
                        ],
                    }).encode())
                assert route == ("POST", collection), route
                self.posts += 1
                return Response(200, (), b"{}")

        declaration = json.dumps({
            "partition": "P", "name": "shop", "resources": [
                {"kind": "tm:ltm:pool", "properties": {"name": "web"}},
            ],
        })
        exchange = DeclaredExchange()
        drivers = {"edge": RestDriver(Connection.exchange(exchange))}
        with tempfile.TemporaryDirectory() as journal, Adaptor.open(drivers, Providers.journal(journal)) as adaptor:
            tx = adaptor.device("edge").declared_workload(declaration, owner="shop", request_id="create")
            tx.load()
            self.assertTrue(tx.preview().is_ready(), tx.preview().blockers)
            self.assertEqual(exchange.posts, 0)
            submitted = tx.submit()
            with Adaptor.open(drivers, Providers.journal(journal)) as reopened:
                device = reopened.device("edge")
                duplicate = device.declared_workload(declaration, owner="shop", request_id="create")
                self.assertEqual(duplicate.submit().id, submitted.id)

                changed = json.loads(declaration)
                changed["resources"][0]["properties"]["description"] = "different workload"
                conflict = device.declared_workload(json.dumps(changed), owner="shop", request_id="create")
                with self.assertRaises(ConflictError) as reused:
                    conflict.submit()
                self.assertEqual(reused.exception.code, "bigip.request.reused")
                self.assertEqual(reopened.run_for_request("create").id, submitted.id)
            self.assertEqual(exchange.posts, 0)
            outcome = tx.commit()
            self.assertTrue(outcome.committed)
            self.assertEqual(exchange.posts, 1)
            self.assertEqual(adaptor.run_for_request("create").id, outcome.run.id)
            device = adaptor.device("edge")
            with self.assertRaises(BigipError):
                device.declared_retirement("shop", owner="shop")
            reused_for_retirement = device.declared_retirement("/P/shop", owner="shop", request_id="create")
            reused_for_retirement.accept_irreversible()
            with self.assertRaises(ConflictError) as reused:
                reused_for_retirement.submit()
            self.assertEqual(reused.exception.code, "bigip.request.reused")
            self.assertEqual(adaptor.run_for_request("create").id, submitted.id)
            self.assertEqual(exchange.deletes, 0)
            retire = device.declared_retirement("/P/shop", owner="shop", request_id="retire")
            retire.load()
            self.assertTrue(retire.preview().irreversible)
            with self.assertRaises(BigipError):
                retire.commit()
            retire.accept_irreversible()
            self.assertTrue(retire.preview().is_ready(), retire.preview().blockers)
            self.assertEqual(exchange.deletes, 0)
            outcome = retire.commit()
            self.assertTrue(outcome.committed)
            self.assertEqual(exchange.deletes, 1)
            self.assertEqual(adaptor.run_for_request("retire").id, outcome.run.id)

        async def check_async():
            exchange = DeclaredExchange()
            drivers = {"edge": RestDriver(Connection.exchange(exchange))}
            with tempfile.TemporaryDirectory() as journal:
                async with AsyncAdaptor.open(drivers, Providers.journal(journal)) as adaptor:
                    tx = adaptor.device("edge").declared_workload(declaration, owner="shop", request_id="create")
                    await tx.load()
                    self.assertTrue(tx.preview().is_ready(), tx.preview().blockers)
                    self.assertEqual(exchange.posts, 0)
                    outcome = await tx.commit()
                    self.assertTrue(outcome.committed)
                    self.assertEqual(exchange.posts, 1)
                    run = await adaptor.run(outcome.run.id)
                    self.assertTrue((await run.outcome()).committed)
                    device = adaptor.device("edge")
                    retire = device.declared_retirement("/P/shop", owner="shop", request_id="retire")
                    await retire.load()
                    self.assertTrue(retire.preview().irreversible)
                    with self.assertRaises(BigipError):
                        await retire.commit()
                    retire.accept_irreversible()
                    self.assertTrue(retire.preview().is_ready(), retire.preview().blockers)
                    self.assertEqual(exchange.deletes, 0)
                    outcome = await retire.commit()
                    self.assertTrue(outcome.committed)
                    self.assertEqual(exchange.deletes, 1)
                    run = await adaptor.run(outcome.run.id)
                    self.assertTrue((await run.outcome()).committed)

        asyncio.run(check_async())

    def test_a_workload_status_keeps_the_words_of_the_device(self) -> None:
        replies = {
            "/mgmt/tm/ltm/pool/~P~web": {
                "fullPath": "/P/web", "generation": 7, "membersReference": {"items": [
                    {"name": "node:80", "fullPath": "/P/node:80", "address": "192.0.2.1", "generation": 7},
                ]},
            },
            "/mgmt/tm/ltm/pool/stats": {"entries": {"web": {"nestedStats": {"entries": {
                "tmName": {"description": "/P/web"},
                "status.availabilityState": {"description": "available"},
                "status.enabledState": {"description": "disabled"},
                "status.statusReason": {"description": "The pool is available"},
            }}}}},
            "/mgmt/tm/sys/folder/~P": {"fullPath": "/P"},
        }

        class StatusExchange(transport.Exchange):
            def send(self, request: Request) -> Response:
                assert request.method == "GET"
                body = replies.get(request.target.split("?")[0])
                return Response(200 if body else 404, (), json.dumps(body or {"code": 404}).encode())

        document = """
version: 1
application: checkout
owner: payments
components:
  service:
    kind: ltm/pool
    role: edge
    name: /P/web
    spec: {members: {"/P/node:80": {ratio: 1}, "/P/gone:80": {ratio: 1}}}
"""
        roles = {"edge": "east-a"}
        drivers = {"east-a": RestDriver(Connection.exchange(StatusExchange()))}
        device = Adaptor.open(drivers).device("east-a")
        report = {status.key.name: status for status in device.workload_status(document, placement=roles)}
        self.assertEqual(
            {name: (status.state, status.no_status) for name, status in report.items()},
            {
                "/P/web": ("available", None),
                "/P/node:80": ("unknown", "not-reported"),
                "/P/gone:80": ("absent", None),
            },
        )
        pool_status = report["/P/web"]
        self.assertIsInstance(pool_status, ObjectStatus)
        self.assertEqual(
            (pool_status.state, pool_status.availability, pool_status.enabled, pool_status.reason),
            ("available", "available", "disabled", "The pool is available"),
        )
        with self.assertRaises(BigipError) as wrong_device:
            device.workload_status(document, placement={"edge": "other"})
        self.assertEqual(wrong_device.exception.code, "bigip.preview.path")

        async def check_async() -> None:
            async with AsyncAdaptor.open(drivers) as adaptor:
                found = await adaptor.device("east-a").workload_status(document, placement=roles)
                self.assertEqual({s.key.name: s.state for s in found}, {n: s.state for n, s in report.items()})

        asyncio.run(check_async())

    def test_as3_drafts_are_local_and_comparison_requires_a_route(self) -> None:
        declaration = '{"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant","Web":{"class":"Application","template":"generic"}}}'
        wire = Driver(fixture())
        with Adaptor.open({"east-a": RestDriver(Connection.exchange(wire))}) as adaptor:
            device = adaptor.device("east-a")
            before = wire.sent
            tx = device.as3_workload(declaration, tenant="Shop", owner="payments", request_id="shop")
            self.assertEqual(tx.request_id, "shop")
            self.assertIsNone(tx.run)
            self.assertFalse(tx.preview().is_ready())
            with self.assertRaises(BigipError) as wrong:
                device.as3_workload(declaration, tenant="Other", owner="payments")
            self.assertEqual(wrong.exception.code, "bigip.preview.path")
            with self.assertRaises(BigipError) as invalid:
                device.as3_workload("{", tenant="Shop", owner="payments")
            self.assertEqual(invalid.exception.code, "bigip.preview.as3")
            self.assertEqual(wire.sent, before)
            with self.assertRaises(BigipError):
                tx.compare(timeout=2)
            self.assertIsNone(tx.run)

        async def check_async() -> None:
            async with AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}) as adaptor:
                tx = adaptor.device("east-a").as3_workload(declaration, tenant="Shop", owner="payments")
                self.assertIsNone(tx.run)
                with self.assertRaises(BigipError):
                    await tx.compare()
                self.assertIsNone(tx.run)

        asyncio.run(check_async())

    def test_baseline_and_workload_drafts_use_their_own_inputs(self) -> None:
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        device = adaptor.device("east-a")
        with self.assertRaises(ValueError):
            device.provisioning("ltm", "invalid")
        provision = device.provisioning("ltm", "minimum", "provision")
        self.assertEqual(provision.request_id, "provision")
        self.assertIn("minimum", json.dumps(provision.stored()))

        reviewed = json.dumps({
            "class": "Device", "schemaVersion": "1.9.0", "async": True,
            "Common": {"class": "Tenant", "license": {"class": "License", "regKey": "private-fixture-value"}},
        })
        with self.assertRaises(BigipError) as missing_version:
            device.onboarding(reviewed, SecretToken("device-doc"))
        self.assertEqual(missing_version.exception.code, "bigip.preview.path")
        onboarding = device.onboarding(reviewed, SecretToken("device-doc", version="v1"))
        stored = json.dumps(onboarding.stored())
        self.assertIn("License", stored)
        self.assertIn("device-doc", stored)
        self.assertNotIn("private-fixture-value", stored)

        document = """
version: 1
application: checkout
owner: payments
components:
  backend:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      load-balancing-mode: ratio-member
  shared:
    kind: ltm/pool
    name: /P/checkout
    management: borrowed
"""
        with self.assertRaises(BigipError) as wrong_device:
            device.workload(document, placement={"edge": "other"})
        self.assertEqual(wrong_device.exception.code, "bigip.preview.path")
        change = device.workload(document, placement={"edge": "east-a"}, request_id="checkout")
        unread = change.preview()
        self.assertEqual(len(unread.as_dict()["requirements"]), len(unread.requirements))
        self.assertIn(pool("/P/backend"), unread.requirements)
        change.load()
        preview = change.preview()
        self.assertNotIn("requirements", preview.as_dict())
        self.assertEqual([unit.writes for unit in preview.units], [("/P/backend",)])
        change.set_audit("always")
        outcome = change.commit()
        self.assertTrue(outcome.committed)
        self.assertIsNotNone(outcome.audit)
        self.assertEqual(adaptor.run_for_request("checkout").id, outcome.run.id)

        digest = "a" * 64
        extension = device.extension_package(
            "install", "example-worker-1.2.0-0001.noarch", "install", sha256=digest,
        )
        self.assertEqual(extension.request_id, "install")
        self.assertIn(digest, json.dumps(extension.stored()))
        with self.assertRaises(BigipError) as invalid_extension:
            device.extension_package("install", "../example-worker-1.2.0-0001.noarch")
        self.assertEqual(invalid_extension.exception.code, "bigip.key.invalid")

        upgrade = device.extension_upgrade(
            "example-worker-1.1.0-0001.noarch", "example-worker-1.2.0-0001.noarch", "upgrade",
        )
        self.assertEqual(upgrade.request_id, "upgrade")

        declared = '{"partition":"P","name":"shop","resources":[]}'
        declared_draft = device.declared_workload(declared, owner="payments", request_id="shop")
        self.assertEqual(declared_draft.request_id, "shop")

        parameters = SecretToken("iapp-parameters", version="r1")
        iapp = device.iapp_creation(
            "/P/shop", template=("/P/web", 5), parameters=parameters, owner="payments", request_id="iapp",
        )
        self.assertEqual(iapp.request_id, "iapp")
        reconfigured = device.iapp_reconfiguration(
            "/P/shop", template=("/P/web", 5), parameters=parameters, owner="payments", request_id="iapp-v2",
        )
        self.assertEqual(reconfigured.request_id, "iapp-v2")
        self.assertIn("reconfigure", json.dumps(reconfigured.stored()))
        retire = device.iapp_retirement("/P/shop", owner="payments", request_id="retire-shop")
        self.assertEqual(retire.request_id, "retire-shop")
        self.assertIn("/P/shop.app/shop", json.dumps(retire.stored()))

        block_id = "9ec8ded9-3d05-4822-92df-ae6b104a1854"
        lx = device.iapps_lx_lifecycle(block_id, action="activate", owner="payments", request_id="lx")
        self.assertEqual(lx.request_id, "lx")

        lx_creation = device.iapps_lx_creation(
            "shop", template=(block_id, 6), inputs=parameters, owner="payments", request_id="lx-create",
        )
        self.assertEqual(lx_creation.request_id, "lx-create")

        lx_update = device.iapps_lx_input_update(block_id, inputs=parameters, owner="payments", request_id="lx-update")
        self.assertEqual(lx_update.request_id, "lx-update")

        async def check_async() -> None:
            async with AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}) as adaptor:
                async_device = adaptor.device("east-a")
                self.assertEqual(async_device.provisioning("ltm", "minimum", "provision").request_id, "provision")
                draft = async_device.onboarding(reviewed, SecretToken("device-doc", version="v1"))
                self.assertNotIn("private-fixture-value", json.dumps(draft.stored()))
                extension = async_device.extension_package("uninstall", "example-worker-1.2.0-0001.noarch", "uninstall")
                self.assertEqual(extension.request_id, "uninstall")
                upgrade = async_device.extension_upgrade(
                    "example-worker-1.1.0-0001.noarch", "example-worker-1.2.0-0001.noarch", "upgrade",
                    sha256="a" * 64,
                )
                self.assertEqual(upgrade.request_id, "upgrade")
                self.assertIn("a" * 64, json.dumps(upgrade.stored()))
                declared_draft = async_device.declared_workload(declared, owner="payments", request_id="shop")
                self.assertEqual(declared_draft.request_id, "shop")
                iapp = async_device.iapp_creation(
                    "/P/shop", template=("/P/web", 5), parameters=parameters, owner="payments", request_id="iapp",
                )
                self.assertEqual(iapp.request_id, "iapp")
                reconfigured = async_device.iapp_reconfiguration(
                    "/P/shop", template=("/P/web", 5), parameters=parameters, owner="payments", request_id="iapp-v2",
                )
                self.assertEqual(reconfigured.request_id, "iapp-v2")
                self.assertIn("reconfigure", json.dumps(reconfigured.stored()))
                retire = async_device.iapp_retirement("/P/shop", owner="payments", request_id="retire-shop")
                self.assertEqual(retire.request_id, "retire-shop")
                self.assertIn("/P/shop.app/shop", json.dumps(retire.stored()))
                lx = async_device.iapps_lx_lifecycle(block_id, action="delete", owner="payments", request_id="lx")
                self.assertEqual(lx.request_id, "lx")
                lx_creation = async_device.iapps_lx_creation(
                    "shop", template=(block_id, 6), inputs=parameters, owner="payments", request_id="lx-create",
                )
                self.assertEqual(lx_creation.request_id, "lx-create")
                lx_update = async_device.iapps_lx_input_update(
                    block_id, inputs=parameters, owner="payments", request_id="lx-update",
                )
                self.assertEqual(lx_update.request_id, "lx-update")
                async_workload = async_device.workload(document, placement={"edge": "east-a"}, request_id="checkout")
                await async_workload.load()
                self.assertEqual(async_workload.preview().as_dict(), preview.as_dict())
                self.assertTrue((await async_workload.commit()).committed)

        asyncio.run(check_async())

    def test_private_authorities_need_a_certificate_and_verification(self) -> None:
        for options in (
            {"ca_pem": "no certificate"},
            {"ca_pem": b""},
            {"ca_file": Path("missing.pem")},
            {"ca_file": "missing.pem", "ca_pem": "no certificate"},
            {"ca_pem": "no certificate", "verify_tls": False},
        ):
            with self.subTest(options), self.assertRaises(ValueError) as raised:
                Connection.https("bigip.example", "admin", **options)
            self.assertEqual(raised.exception.code, "bigip.connection.ca")
        with self.assertRaises(TypeError):
            Connection.https("bigip.example", "admin", ca_pem=1)

    def test_a_load_names_a_kind_or_keys(self) -> None:
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).device("east-a")
        with self.assertRaises(ValueError):
            device.load()
        with self.assertRaises(ValueError):
            device.load(name="/P/checkout")
        with self.assertRaises(BigipError) as raised:
            device.load("ltm/pool", follow=["no-such-link"])
        self.assertEqual(raised.exception.code, "bigip.load.unknown")
        with self.assertRaises(BigipError):
            device.key("ltm/no-such-kind", "/Common/x")

    def test_a_customer_source_gives_the_same_view_and_preview_and_rest_writes(self) -> None:
        built_in = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        expected_view = built_in.device("east-a").load(keys=[pool(POOL)])
        expected = edit(built_in.device("east-a"))
        expected.load()

        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory())
        adaptor.add_source("east-a", Inventory(device), place=Place.ANY)
        view = adaptor.device("east-a").load(keys=[pool(POOL)])
        self.assertTrue(view.same_facts(expected_view))
        observed = view.observation(pool(POOL))
        assert observed is not None
        self.assertEqual(observed.source, "inventory")

        with edit(adaptor.device("east-a")) as tx:
            tx.load()
            preview = tx.preview()
            self.assertEqual(preview.as_dict(), expected.preview().as_dict())
            self.assertEqual(preview.units[0].writes, (f"{POOL}.members.{WEB1}",))
            self.assertEqual(preview.changes[0].path, ("members", WEB1, "ratio"))
            outcome = tx.commit()
        self.assertTrue(outcome.committed)
        self.assertEqual((device.ratio(POOL, WEB1), device.ratio(POOL, WEB2)), (5, 1))
        self.assertEqual(device.commits, 1)
        self.assertTrue(any(m == "PATCH" and p.startswith("/mgmt/tm/transaction/") for m, p in device.log))

    def test_a_profile_with_an_account_refuses_what_its_role_does_not_permit(self) -> None:
        device = fixture()
        device.add_user("tenant-op", "tmsh", "P", "operator")
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(device).with_account("tenant-op"))}, providers=Providers.in_memory()
        )
        with self.assertRaises(DeniedError) as refused:
            edit(adaptor.device("east-a")).commit()
        self.assertEqual(refused.exception.code, "bigip.access.not-in-role")
        self.assertEqual(device.ratio(POOL, WEB1), 2)

    def test_a_driver_of_the_program_carries_the_write(self) -> None:
        device = fixture()
        driver = Driver(device)
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
        outcome = edit(adaptor.device("east-a"), request_id="change-1").commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 5)
        self.assertGreater(driver.sent, 3)
        self.assertEqual(adaptor.run(outcome.run.id).status().state, "committed")

        reverted = outcome.revert()
        self.assertTrue(reverted.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 2)

    def test_a_list_of_drivers_reads_and_writes_through_its_first_driver(self) -> None:
        device = fixture()
        driver = Driver(device)
        drivers = [TmshDriver(Connection.fixture(device)), RestDriver(Connection.exchange(driver))]
        adaptor = Adaptor.open({"east-a": drivers})
        view = adaptor.device("east-a").load(keys=[pool(POOL)])
        observed = view.observation(pool(POOL))
        assert observed is not None
        # tmsh answers first and gives each field that it reads.
        self.assertEqual(observed.source, "tmsh")
        name = next(iter(observed.fields))
        self.assertEqual(observed.source_of(name), "tmsh")
        self.assertEqual(observed.sources, {})
        for difference in view.differences():
            self.assertEqual(difference.source, "tmsh")
            self.assertTrue(difference.others)

        with edit(adaptor.device("east-a"), request_id="ordered-1") as tx:
            tx.load()
            # tmsh carries the whole change, so it is one switch, not groups.
            self.assertEqual(tx.preview().groups, [])
            tx.accept_ordered()
            outcome = tx.commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 5)
        # REST only read the version and the base MAC, to prove that both reach one device.
        self.assertEqual([m for m, _ in device.log if m in ("POST", "PUT", "PATCH", "DELETE")], [])
        self.assertEqual(driver.sent, 2)
        outcome.accept_ordered()

    def test_explicit_and_legacy_compositions_use_the_same_first_driver(self) -> None:
        for form in ("list", "tuple", "explicit"):
            with self.subTest(form=form):
                wire = fixture()
                children = [TmshDriver(Connection.fixture(wire)), RestDriver(Connection.fixture(wire))]
                driver: bigip_control.Driver | Sequence[bigip_control.Driver]
                if form == "explicit":
                    driver = ListDriver(children, rule="ordered")
                elif form == "tuple":
                    driver = tuple(children)
                else:
                    driver = children
                with Adaptor.open({"east": driver}) as adaptor:
                    view = adaptor.device("east").load(keys=[pool(POOL)])
                    observation = view.observation(pool(POOL))
                    assert observation is not None
                    self.assertEqual(observation.source, "tmsh")
                self.assertEqual(wire.commits, 0)

    def test_cache_is_opt_in_and_checked_qualification_reads_the_source(self) -> None:
        wire = fixture()
        drivers = ListDriver([RestDriver(Connection.exchange(wire))], rule="ordered")
        cached = CachedDriver(drivers, max_age=60, max_bytes=1 << 20)
        with Adaptor.open({"east": cached}) as adaptor:
            device = adaptor.device("east")
            key = device.key(Pool, POOL)
            first = device.load_kept(keys=[key], max_age=60).get(key)
            assert first is not None
            self.assertEqual(first.members[WEB1].ratio, 2)

            wire.operator_edit(POOL, WEB1, ratio=3)
            kept = device.load_kept(keys=[key], max_age=60).get(key)
            assert kept is not None
            self.assertEqual(kept.members[WEB1].ratio, 2)

            with edit(device, "cache-stale", ratio=5) as transaction:
                transaction.load()
                self.assertTrue(transaction.preview().is_ready())
                wire.operator_edit(POOL, WEB1, ratio=4)
                with self.assertRaises(StaleError):
                    transaction.qualify()
                self.assertIsNone(transaction.run)

            fresh = device.load(keys=[key]).get(key)
            assert fresh is not None
            self.assertEqual(fresh.members[WEB1].ratio, 4)
            wire.operator_edit(POOL, WEB1, ratio=5)
            explicit_fresh = device.load_kept(keys=[key], max_age=0).get(key)
            assert explicit_fresh is not None
            self.assertEqual(explicit_fresh.members[WEB1].ratio, 5)
            for age in (-1.0, float("inf"), float("nan")):
                with self.subTest(age=age), self.assertRaises(ValueError):
                    device.load_kept(keys=[key], max_age=age)
        self.assertEqual(wire.commits, 0)
        self.assertEqual({method for method, _ in wire.log}, {"GET"})

    def test_async_exchange_and_provider_flags_survive_nested_drivers(self) -> None:
        wire = fixture()
        loops = set()

        class Exchange(transport.Exchange):
            async def send(self, request: Request) -> Response:  # type: ignore[override]
                loops.add(asyncio.get_running_loop())
                return wire.send(request)

        async def credentials(_authority: str, _account: str) -> str:
            raise AssertionError("This unauthenticated fixture must not consult credentials")

        child = RestDriver(Connection.exchange(Exchange()))
        inner = ListDriver([CachedDriver(child, max_age=60)], rule="ordered")
        outer = CachedDriver(ListDriver([inner], rule="ordered"), max_age=60)
        with self.assertRaises(UnsupportedError) as exchange_refusal:
            Adaptor.open({"east": outer})
        self.assertEqual(exchange_refusal.exception.code, "bigip.call.async-in-sync")
        sync_child = CachedDriver(RestDriver(Connection.exchange(wire)), max_age=60)
        providers = Providers(credentials=credentials)
        with self.assertRaises(UnsupportedError) as credentials_refusal:
            Adaptor.open({"east": sync_child}, providers)
        self.assertEqual(credentials_refusal.exception.code, "bigip.call.async-in-sync")
        self.assertEqual(wire.log, [])

        async def read() -> None:
            async with AsyncAdaptor.open({"east": outer}, providers) as adaptor:
                device = adaptor.device("east")
                key = device.key(Pool, POOL)
                first = (await device.load_kept(keys=[key], max_age=60)).get(key)
                assert first is not None
                self.assertEqual(first.members[WEB1].ratio, 2)
                wire.operator_edit(POOL, WEB1, ratio=3)
                kept = (await device.load_kept(keys=[key], max_age=60)).get(key)
                assert kept is not None
                self.assertEqual(kept.members[WEB1].ratio, 2)
                fresh = (await device.load(keys=[key])).get(key)
                assert fresh is not None
                self.assertEqual(fresh.members[WEB1].ratio, 3)
                self.assertEqual(loops, {asyncio.get_running_loop()})

        asyncio.run(read())
        self.assertEqual(wire.commits, 0)

    def test_cache_cannot_hide_a_commit_during_lost_reply_recovery(self) -> None:
        wire = fixture()
        rest = RestDriver(Connection.exchange(wire))
        driver = CachedDriver(ListDriver([rest], rule="ordered"), max_age=60)
        with Adaptor.open({"east": driver}) as adaptor:
            device = adaptor.device("east")
            key = device.key(Pool, POOL)
            first = device.load_kept(keys=[key], max_age=60).get(key)
            assert first is not None
            self.assertEqual(first.members[WEB1].ratio, 2)

            wire.fault("PATCH", "/mgmt/tm/transaction/", True)
            with self.assertRaises(InDoubtError) as doubt:
                edit(device, "cache-recovery", ratio=5).commit()
            current = device.load_kept(keys=[key], max_age=60).get(key)
            assert current is not None
            self.assertEqual(current.members[WEB1].ratio, 5)
            self.assertTrue(adaptor.run(doubt.exception.run.id).outcome().committed)
            self.assertEqual(wire.commits, 1)

    def test_composition_validates_rule_children_and_cache_age(self) -> None:
        leaf = RestDriver(Connection.exchange(fixture()))
        with self.assertRaises(ValueError):
            ListDriver([leaf], rule="unknown")
        with self.assertRaises(TypeError):
            ListDriver([TmuiDriver(leaf.connection)], rule="ordered")
        with self.assertRaises(ValueError):
            CachedDriver(leaf, max_age=float("nan"))
        with self.assertRaises(BigipError) as refused:
            Adaptor.open({"east": ListDriver([], rule="ordered")})
        self.assertEqual(refused.exception.code, "bigip.adaptor.drivers")

    def test_a_list_of_drivers_takes_only_rest_and_tmsh(self) -> None:
        drivers = [RestDriver(Connection.fixture(fixture())), ArchiveDriver(Connection.bytes("a.scf", b""))]
        with self.assertRaises(BigipError) as refused:
            Adaptor.open({"east-a": drivers})
        self.assertEqual(refused.exception.code, "bigip.adaptor.drivers")
        with self.assertRaises(TypeError):
            Adaptor.open({"east-a": TmuiDriver(Connection.fixture(fixture()))})

    def test_an_incomplete_baseline_is_refused_before_anything_is_sent(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        adaptor.add_source("east-a", Inventory(device, complete=False))
        tx = edit(adaptor.device("east-a"))
        tx.load()
        self.assertEqual(tx.preview().blocker_codes, ["bigip.preview.incomplete-baseline"])
        with self.assertRaises(StaleError) as refused:
            tx.commit()
        self.assertEqual(refused.exception.class_, "stale")
        self.assertTrue(all(method == "GET" for method, _ in device.log))

    def test_an_overlapping_writer_gives_stale(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = edit(adaptor.device("east-a"))
        tx.load()
        device.operator_edit(POOL, WEB2, ratio=3)
        with self.assertRaises(StaleError) as refused:
            tx.qualify()
        self.assertEqual(refused.exception.code, "bigip.preview.changed")
        self.assertFalse(refused.exception.retryable())
        self.assertIsInstance(refused.exception, BigipError)
        self.assertEqual(device.commits, 0)

    def test_a_reused_request_id_is_a_conflict(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = edit(adaptor.device("east-a"), request_id="same")
        run = tx.submit()
        self.assertEqual(tx.submit().id, run.id)
        self.assertTrue(run.outcome().committed)
        with self.assertRaises(ConflictError) as reused:
            edit(adaptor.device("east-a"), request_id="same", ratio=9).submit()
        self.assertEqual(reused.exception.code, "bigip.request.reused")

    def test_journal_namespace_binds_to_one_journal(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            namespace = root / "authority"
            namespace.mkdir()
            journal = root / "runs"
            self.assertIsInstance(Providers.journal(root / "unscoped"), Providers)

            if os.name == "posix":
                Providers.journal(journal, namespace=namespace)
                Providers.journal(journal, namespace=namespace)
                journal = root / "different-journal"
            with self.assertRaises(UnsupportedError) as refused:
                Providers.journal(journal, namespace=namespace)
            self.assertEqual(refused.exception.code, "bigip.journal.estate")

    def test_a_lost_reply_of_the_commit_resumes_and_is_never_sent_again(self) -> None:
        device = fixture()
        with tempfile.TemporaryDirectory() as journal:
            adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.journal(journal))
            device.fault("PATCH", "/mgmt/tm/transaction/", True)
            with self.assertRaises(InDoubtError) as doubt:
                edit(adaptor.device("east-a"), request_id="lost").commit()
            self.assertFalse(doubt.exception.retryable())
            self.assertEqual(device.commits, 1)

            later = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.journal(journal))
            self.assertEqual(doubt.exception.last_attempt.delivery, "maybe-delivered")
            outcome = later.run(doubt.exception.run.id).outcome()
            self.assertTrue(outcome.committed)
            self.assertEqual(device.commits, 1)
            self.assertEqual(device.ratio(POOL, WEB1), 5)


    def test_a_prepared_transaction_switches_on_commit_or_stops(self) -> None:
        device = fixture()
        device.add_portal("/P/portal")
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory())
        east = adaptor.device("east-a")
        item = east.key("apm/policy/policy-item", "/P/portal_ent")

        tx = edit(east, ratio=7)
        tx.set(item, ["caption"], "Begin")
        tx.set_hold_limit(120)
        prepared = tx.prepare()
        self.assertEqual(len(prepared.preview.units), 3)
        self.assertEqual(prepared.run.status().state, "prepared")
        self.assertEqual(tx.run.id, prepared.run.id)
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (2, 6))
        self.assertTrue(prepared.commit().committed)
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (7, 0))
        with self.assertRaises(ConflictError):
            prepared.stop()

        tx = edit(east, ratio=3)
        tx.set(item, ["caption"], "Again")
        stopped = tx.prepare().stop()
        self.assertEqual(stopped.state, "stopped")
        self.assertIsInstance(stopped.cause, CancelledError)
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (7, 0))

if __name__ == "__main__":
    unittest.main()
