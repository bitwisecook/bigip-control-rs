# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The generated classes of ``bigip_control.document``."""

import json
import unittest
from collections.abc import Mapping
from datetime import datetime, timezone
from ipaddress import ip_address
from pathlib import Path

from bigip_control import Adaptor, Connection
from bigip_control.document import (
    DeviceLink,
    DocumentObject,
    UnknownObject,
    as3,
    declarative_api,
    fast,
    iapps,
    iapps_lx,
    onboarding,
)
from bigip_control.errors import (
    BigipError,
    InvalidError,
    NotFoundError,
    NotLoadedError,
    UnsupportedError,
)
from bigip_control.model import auth, ltm, net, sys
from bigip_control.model.addresses import Network

FIXTURES = Path(__file__).parents[4] / "fixtures"


def read(name: str) -> str:
    return (FIXTURES / "documents" / name).read_text()


class As3Test(unittest.TestCase):
    def setUp(self) -> None:
        self.document = as3.parse(read("as3.json"), as3.Adc)
        shop = self.document.root.objects.of(as3.Tenant)["shop"]
        self.web = shop.objects.of(as3.Application)["web"]

    def test_a_service_leads_to_its_certificate_and_key(self) -> None:
        self.assertNotIn("error", [one.level for one in self.document.findings])
        (service,) = self.document.all(as3.ServiceHttps)
        assert isinstance(service.server_tls, as3.TlsServer)
        entry = service.server_tls.certificates[0]
        assert isinstance(entry, as3.TlsServerCertificates)
        certificate = entry.certificate
        assert isinstance(certificate, as3.Certificate)
        self.assertEqual(certificate.certificate, "fixture certificate")
        self.assertEqual(certificate.private_key, "fixture-hush-key")
        self.assertEqual(
            [use.path for use in certificate.node.used_by],
            ["/shop/web/tls/certificates/0/certificate"],
        )
        self.assertIs(certificate.node.used_by[0].object, entry)

    def test_a_link_gives_the_object_and_used_by_goes_back(self) -> None:
        (service,) = self.document.all(as3.ServiceHttps)
        pool = service.pool
        assert isinstance(pool, as3.Pool)
        self.assertIs(pool, self.web.objects.of(as3.Pool)["pool"])
        self.assertIs(pool, self.document.at("/shop/web/pool"))
        assert pool.monitors is not None
        word, health = pool.monitors
        self.assertEqual(word, "http")
        assert isinstance(health, as3.MonitorHttp)
        self.assertIsInstance(health, as3.Monitor)
        self.assertEqual(health.receive, "ok")
        self.assertIs(health.node.parent, self.web)
        self.assertEqual((health.node.name, health.node.path), ("health", "/shop/web/health"))
        self.assertEqual(self.document.all(as3.Monitor), [health])
        assert service.irules is not None
        (rule,) = service.irules
        self.assertIsInstance(rule, as3.IRule)

    def test_each_value_has_its_type(self) -> None:
        (service,) = self.document.all(as3.ServiceHttps)
        addresses = service.virtual_addresses
        assert isinstance(addresses, tuple)
        first, second = addresses
        assert isinstance(first, Network) and isinstance(second, Network)
        self.assertEqual((first.address.ip, first.bare), (ip_address("192.0.2.10"), True))
        self.assertEqual((second.length, second.bare), (128, False))
        self.assertEqual(service.virtual_port, 443)
        (pool,) = self.document.all(as3.Pool)
        mode = pool.load_balancing_mode
        self.assertIs(mode, as3.PoolLoadBalancingMode.LEAST_CONNECTIONS_MEMBER)
        controls = self.document.root.controls
        assert controls is not None
        self.assertEqual(
            controls.archive_timestamp,
            datetime(2026, 12, 24, 18, 30, tzinfo=timezone.utc),
        )

    def test_a_property_that_is_not_there_gives_its_default_or_none(self) -> None:
        (pool,) = self.document.all(as3.Pool)
        self.assertEqual((pool.minimum_members_active, pool.label), (1, None))
        self.assertFalse(pool.node.has("minimumMembersActive"))
        self.assertTrue(pool.node.has("loadBalancingMode"))

    def test_a_link_to_the_device_finds_its_object_in_a_view(self) -> None:
        (service,) = self.document.all(as3.ServiceHttps)
        link = service.profile_http
        assert isinstance(link, DeviceLink)
        self.assertEqual((link.path, link.kinds), ("/Common/http", ("ltm/profile/http",)))
        source = FIXTURES / "checkout.scf"
        device = Adaptor.open({"east-a": Connection.file(source)}).device("east-a")
        view = device.load(ltm.Pool)
        pool = next(iter(view.all(ltm.Pool).values()))
        self.assertEqual(DeviceLink(pool.name, ("ltm/pool",)).find(view), pool)
        for kinds in (("ltm/profile/http",), ("ltm/monitor/*",), ()):
            with self.subTest(kinds), self.assertRaises(NotLoadedError):
                DeviceLink("/Common/none", kinds).find(view)

    def test_parse_takes_the_class_of_one_object(self) -> None:
        monitor = {"class": "Monitor", "monitorType": "http"}
        self.assertIsInstance(as3.parse(monitor, as3.MonitorHttp).root, as3.MonitorHttp)
        self.assertIsInstance(as3.parse(monitor, as3.Monitor).root, as3.MonitorHttp)
        with self.assertRaises(InvalidError):
            as3.parse(monitor, as3.MonitorTcp)
        with self.assertRaises(TypeError):
            as3.parse(monitor, fast.Template)

    def test_a_document_cannot_change(self) -> None:
        (pool,) = self.document.all(as3.Pool)
        with self.assertRaises(AttributeError):
            pool.label = "x"  # type: ignore[misc]
        with self.assertRaises(AttributeError):
            pool.labl = "x"
        pool.node.json["label"] = "x"
        self.assertNotIn("label", pool.node.json)
        self.assertEqual(self.document.json, json.loads(read("as3.json")))


class OnboardingTest(unittest.TestCase):
    def test_a_number_can_be_a_text_or_a_pointer(self) -> None:
        document = onboarding.parse(read("do.json"), onboarding.Device)
        self.assertNotIn("error", [one.level for one in document.findings])
        assert document.root.common is not None
        vlans = document.root.common.objects.of(onboarding.Vlan)
        self.assertEqual((vlans["internal"].tag, vlans["external"].tag), (4094, 7))
        interface = vlans["internal"].interfaces[0]
        self.assertEqual((interface.name.path, interface.tagged), ("1.1", True))

    def test_a_self_ip_leads_to_its_vlan_and_its_traffic_group(self) -> None:
        document = onboarding.parse(read("do.json"))
        (own,) = document.all(onboarding.SelfIp)
        self.assertIs(own.vlan, document.at("/Common/internal"))
        self.assertEqual((own.address.length, own.address.address.route_domain), (24, 2))
        assert isinstance(own.traffic_group, DeviceLink)
        self.assertEqual(own.traffic_group.path, "/Common/traffic-group-local-only")

    def test_a_block_gives_its_native_object(self) -> None:
        document = onboarding.parse(read("do.json"), onboarding.Device)
        whole = onboarding.parse(read("do.json"))
        (own,) = whole.all(onboarding.SelfIp)
        address = own.object
        self.assertIsInstance(address, net.Self)
        self.assertEqual(address.name, "/Common/internal-self")
        assert isinstance(own.vlan, onboarding.Vlan)
        self.assertEqual(address.vlan, own.vlan.object)
        self.assertEqual(own.vlan.object.tag, 4094)
        (admin,) = whole.all(onboarding.User)
        self.assertIsInstance(admin.object, auth.User)
        assert isinstance(whole.root, onboarding.Device)
        self.assertEqual(len(whole.root.view.all(net.Vlan)), 2)
        # A document that is only one object has no names for its native objects.
        with self.assertRaises(ValueError):
            _ = document.all(onboarding.Vlan)[0].object

    def test_a_block_with_a_secret_name_gives_its_native_object(self) -> None:
        (community,) = onboarding.parse(read("do-faults.json")).all(onboarding.SnmpCommunity)
        self.assertEqual(community.node.name, "fixture-hush-community")
        self.assertIsInstance(community.object, sys.SnmpCommunities)
        self.assertEqual(community.object.name, "/Common/hidden-1")

    def test_a_fault_is_an_error_at_the_read(self) -> None:
        document = onboarding.parse(read("do-faults.json"))
        self.assertEqual([one.level for one in document.findings].count("error"), 2)
        wrong, none = document.at("/Common/wrong-type"), document.at("/Common/no-value")
        assert isinstance(wrong, onboarding.Vlan) and isinstance(none, onboarding.Vlan)
        own, route = document.at("/Common/no-vlan"), document.at("/Common/no-object")
        assert isinstance(own, onboarding.SelfIp) and isinstance(route, onboarding.RouteMap)
        entry = (route.entries or ())[0]
        match = entry.match
        assert match is not None
        for read_it, kind, code in (
            (lambda: wrong.tag, InvalidError, "bigip.document.type"),
            (lambda: none.tag, NotFoundError, "bigip.document.no-object"),
            (lambda: own.vlan, InvalidError, "bigip.document.missing"),
            (lambda: match.as_path, NotFoundError, "bigip.document.no-object"),
        ):
            with self.subTest(code), self.assertRaises(kind) as caught:
                read_it()
            with self.subTest(code):
                self.assertEqual(caught.exception.code, code)

    def test_a_class_or_a_word_without_types_gives_an_unknown_object(self) -> None:
        document = onboarding.parse(read("do-faults.json"))
        for name in ("later-class", "later-word"):
            self.assertIsInstance(document.at(f"/Common/{name}"), UnknownObject)
        later = document.at("/Common/later-class")
        assert later is not None
        self.assertEqual(later.node.json["size"], 5)

    def test_no_text_for_a_person_shows_a_secret(self) -> None:
        for name in ("do.json", "do-faults.json"):
            document = onboarding.parse(read(name))
            shown = [
                repr(document),
                *map(str, document.findings),
                *map(repr, document.findings),
            ]
            for one in document.all(DocumentObject):
                shown += [repr(one), str(one.node), repr(one.node)]
                for member in dir(type(one)):
                    try:
                        getattr(one, member)
                    except BigipError as error:
                        shown.append(str(error))
            self.assertNotIn("hush", "\n".join(shown))
        with self.assertRaises(InvalidError) as caught:
            as3.parse('{"passphrase": "hush')
        self.assertNotIn("hush", str(caught.exception))
        self.assertIsNone(caught.exception.__context__)


class OtherEnginesTest(unittest.TestCase):
    def test_fast_selects_the_parameters_with_the_name_of_the_template(self) -> None:
        document = fast.parse(
            {
                "name": "bigip-fast-templates/http",
                "parameters": {
                    "tenant_name": "shop",
                    "application_name": "web",
                    "virtual_address": "192.0.2.1",
                    "pool_members": [{"serverAddresses": ["198.51.100.1"]}],
                },
            }
        )
        root = document.root
        assert isinstance(root, fast.FastApplicationDefinitionBigipFastTemplatesHttp)
        parameters = root.parameters
        assert isinstance(parameters, fast.HttpParameters) and parameters.pool_members
        self.assertEqual(str(parameters.pool_members[0].server_addresses[0]), "198.51.100.1")
        other = fast.parse({"name": "mine/other", "parameters": {"size": 5}}).root
        assert isinstance(other, fast.FastApplicationDefinition)
        assert isinstance(other.parameters, Mapping)
        self.assertEqual(other.parameters["size"], 5)

    def test_an_iapp_has_its_template_and_its_tables(self) -> None:
        root = iapps.parse(
            {
                "name": "shop",
                "template": "/Common/f5.http",
                "trafficGroup": "traffic-group-1",
                "tables": [
                    {
                        "name": "members",
                        "columnNames": ["addr"],
                        "rows": [{"row": ["192.0.2.1"]}],
                    }
                ],
            }
        ).root
        assert isinstance(root, iapps.Service) and isinstance(root.template, DeviceLink)
        self.assertEqual(root.template.kinds, ("sys/application/template",))
        assert root.tables and root.tables[0].rows
        self.assertEqual(root.tables[0].rows[0].row, ("192.0.2.1",))

    def test_an_input_of_iapps_lx_has_the_type_that_it_names(self) -> None:
        address = "https://localhost/mgmt/tm/ltm/pool/~Common~web"
        root = iapps_lx.parse(
            {
                "name": "shop",
                "inputProperties": [
                    {"id": "port", "type": "NUMBER", "value": 80},
                    {"id": "pool", "type": "REFERENCE", "value": {"link": address}},
                ],
            }
        ).root
        assert root.input_properties is not None
        port, pool = root.input_properties
        assert isinstance(port, iapps_lx.PropertyNumber)
        assert isinstance(pool, iapps_lx.PropertyReference)
        self.assertEqual(port.value, 80)
        assert isinstance(pool.value, DeviceLink)
        self.assertEqual((pool.value.path, pool.value.address), ("/Common/web", address))

    def test_a_resource_is_an_object_of_its_native_kind(self) -> None:
        root = declarative_api.parse(read("declared.json")).root
        server, unknown, pool = root.resources
        assert isinstance(server.object, ltm.Virtual) and isinstance(pool.object, ltm.Pool)
        self.assertEqual(server.object.name, "/Store/shop/https")
        self.assertEqual(server.object.default_pool, pool.object)
        self.assertEqual(list(pool.object.members), ["192.0.2.9:80"])
        self.assertEqual(list(root.view.all(ltm.Virtual)), ["/Store/shop/https"])
        with self.assertRaises(UnsupportedError) as caught:
            _ = unknown.object
        self.assertEqual(caught.exception.code, "bigip.declared.kind")


if __name__ == "__main__":
    unittest.main()
