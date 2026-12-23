# SPDX-License-Identifier: MIT

import json
from pathlib import Path
import pickle
from socketserver import BaseRequestHandler, TCPServer
from threading import Thread
from time import monotonic
import unittest
from unittest.mock import patch

from bigip_control import estate
from bigip_control import BigipError, Connection, InvalidError, Providers, RestDriver
from bigip_control.driver.declared import Declaration, Resource, plan
from bigip_control.driver.rest import Route
from bigip_control.model import ObjectId
from bigip_control.transport import Exchange
from bigip_control.driver.rest import Response
from bigip_control.secret import (
    ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver, EnvSecretResolver, KeyValueSecretResolver,
    SecretAgent, SecretError, SecretLookup, SecretMap, SecretReason, SecretToken, resolve,
)

VALUE = "sentinel-hunter2"
PROBE = SecretToken("checkout-probe")
MAP = """
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
"""
FIXTURES = Path(__file__).resolve().parents[4] / "fixtures"
FIXTURE = FIXTURES / "estate/checkout-rehearsal.json"
EXPECTED = json.loads((FIXTURES / "secrets/expected.json").read_text())


def agent(source=lambda lookup: VALUE):
    return SecretAgent(SecretMap.loads(MAP), {"vault": source})


class TokenTest(unittest.TestCase):
    def test_a_token_has_one_text_and_one_json_form(self):
        token = SecretToken("kv/shop/probe", source="vault-prod", version="12")
        self.assertEqual(str(token), "kv/shop/probe in vault-prod version 12")
        self.assertEqual(token.to_wire(), {"source": "vault-prod", "secret": "kv/shop/probe", "version": "12"})
        self.assertEqual(PROBE.to_wire(), {"secret": "checkout-probe"})

    def test_a_declaration_accepts_a_token_and_not_a_value(self):
        def monitor(password):
            return Declaration("/Common/shop", [Resource("tm:ltm:monitor:http", {"name": "web", "password": password})])

        plan(None, monitor(PROBE))
        with self.assertRaises(InvalidError) as raised:
            plan(None, monitor(VALUE))
        self.assertNotIn(VALUE, str(raised.exception))


class MapTest(unittest.TestCase):
    def test_a_lookup_has_the_source_and_the_location(self):
        secret_map = SecretMap.loads(MAP)
        self.assertEqual(secret_map.sources, {"vault-prod": "vault"})
        self.assertEqual(secret_map.names, ("checkout-probe",))
        self.assertEqual(SecretMap(secret_map.to_wire()), secret_map)
        lookup = secret_map.lookup("checkout", PROBE)
        self.assertEqual((lookup.kind, lookup.location, lookup.version), ("vault", "kv/shop/probe#password", "3"))
        self.assertEqual(lookup.settings, {"address": "https://vault.shop.example:8200"})
        with self.assertRaises(SecretError) as raised:
            secret_map.lookup("bank", PROBE)
        self.assertIs(raised.exception.reason, SecretReason.NOT_ALLOWED)
        with self.assertRaises(TypeError):
            secret_map.lookup("checkout", "checkout-probe")

    def test_an_error_does_not_repeat_the_map(self):
        for text in (f"{MAP}password = '{VALUE}'", f"token = {VALUE}"):
            with self.assertRaises(InvalidError) as raised:
                SecretMap.loads(text)
            self.assertNotIn(VALUE, str(raised.exception))


class AgentTest(unittest.TestCase):
    def test_a_value_is_hidden_and_the_end_of_with_clears_it(self):
        agent().check("checkout", PROBE)
        with agent().get("checkout", PROBE) as value:
            self.assertEqual((value.reveal(), value.reveal_bytes(), len(value)), (VALUE, VALUE.encode(), len(VALUE)))
            self.assertNotIn(VALUE, f"{value} {value!r}")
            for save in (pickle.dumps, json.dumps):
                with self.assertRaises(TypeError):
                    save(value)
        self.assertEqual(value.reveal(), "")

    def test_each_failure_has_a_reason(self):
        def fail(lookup):
            raise OSError(VALUE)

        for source, reason in (
            (fail, SecretReason.RESOLVER_FAILED), (lambda lookup: None, SecretReason.NOT_FOUND),
            (lambda lookup: 5, SecretReason.RESOLVER_FAILED), (lambda lookup: b"\xff", SecretReason.INVALID_VALUE),
            (lambda lookup: "", SecretReason.INVALID_VALUE), (lambda lookup: "$M$" + VALUE, SecretReason.INVALID_VALUE),
        ):
            with self.subTest(reason), self.assertRaises(SecretError) as raised:
                agent(source).check("checkout", PROBE)
            self.assertIs(raised.exception.reason, reason)
            self.assertNotIn(VALUE, str(raised.exception))
        with self.assertRaises(SecretError) as raised:
            SecretAgent(SecretMap.loads(MAP), {}).check("checkout", PROBE)
        self.assertIs(raised.exception.reason, SecretReason.NO_RESOLVER)
        with self.assertRaises(SecretError) as raised:
            agent().check("checkout", SecretToken("two words"))
        self.assertIs(raised.exception.reason, SecretReason.INVALID_TOKEN)


    def test_a_driver_uses_an_agent_as_its_resolver(self):
        shop = agent(lambda lookup: f"{lookup.location} {lookup.version}").for_application("checkout")
        self.assertEqual(resolve(shop, PROBE).reveal(), "kv/shop/probe#password 3")
        newer = SecretToken("kv/shop/other", source="vault-prod", version="4")
        self.assertEqual(resolve(shop, newer).reveal(), "kv/shop/other 4")
        with self.assertRaises(SecretError) as raised:
            resolve(agent().for_application("bank"), PROBE)
        self.assertIs(raised.exception.reason, SecretReason.NOT_ALLOWED)

    def test_a_chain_continues_only_if_the_source_has_no_secret(self):
        empty = agent(lambda lookup: None)
        chain = ChainSecretResolver(empty.for_application("checkout"), lambda lookup: "last")
        self.assertEqual(resolve(chain, PROBE).reveal(), "last")
        with self.assertRaises(SecretError) as raised:
            resolve(ChainSecretResolver(empty.for_application("bank"), lambda lookup: "last"), PROBE)
        self.assertIs(raised.exception.reason, SecretReason.NOT_ALLOWED)
        with self.assertRaises(SecretError) as raised:
            empty.get("checkout", PROBE)
        self.assertIs(raised.exception.reason, SecretReason.NOT_FOUND)


class ResolverTest(unittest.TestCase):
    def assert_finds(self, resolver, expected):
        for location, value in expected.items():
            with self.subTest(location):
                self.assertEqual(resolver.resolve(SecretLookup(location)), value)

    def test_a_file_gives_each_name_its_value(self):
        self.assert_finds(DotEnvSecretResolver(FIXTURES / "secrets/example.env"), EXPECTED["example.env"])
        self.assert_finds(KeyValueSecretResolver(FIXTURES / "secrets/example.properties"), EXPECTED["example.properties"])
        prefixed = DotEnvSecretResolver(FIXTURES / "secrets/example.env", prefix="KV_")
        self.assertEqual(prefixed.resolve(SecretLookup("shop-api-key")), "sentinel-path")

    def test_an_error_in_a_file_has_the_line_and_not_its_text(self):
        for name, place in EXPECTED["failures"].items():
            kind = DotEnvSecretResolver if name.endswith(".env") else KeyValueSecretResolver
            with self.subTest(name), self.assertRaises(ValueError) as raised:
                kind(FIXTURES / "secrets" / name).resolve(SecretLookup("good"))
            self.assertTrue(str(raised.exception).startswith(place))
            self.assertNotIn("sentinel", str(raised.exception))

    def test_the_environment_uses_capital_letters(self):
        for location, variable in EXPECTED["environment"].items():
            with patch.dict("os.environ", {variable: VALUE, "BIGIP_" + variable: "prefixed"}):
                self.assertEqual(resolve(EnvSecretResolver(), SecretToken(location)).reveal(), VALUE)
                self.assertEqual(resolve(EnvSecretResolver("BIGIP_"), SecretToken(location)).reveal(), "prefixed")
        with self.assertRaises(SecretError) as raised:
            resolve(EnvSecretResolver(), SecretToken("checkout-probe", version="2"))
        self.assertIs(raised.exception.reason, SecretReason.RESOLVER_FAILED)

    def test_arguments_give_the_last_value_for_a_name(self):
        arguments = EXPECTED["arguments"]
        self.assert_finds(ArgumentSecretResolver(arguments["given"]), arguments["expected"])
        with patch("sys.argv", ["program", *arguments["given"]]):
            self.assert_finds(ArgumentSecretResolver(), arguments["expected"])
        for refused in arguments["refused"]:
            with self.subTest(refused), self.assertRaises(ValueError) as raised:
                ArgumentSecretResolver(refused)
            self.assertNotIn("sentinel", str(raised.exception))

    def test_a_chain_stops_at_the_first_value_or_failure(self):
        pairs = KeyValueSecretResolver(FIXTURES / "secrets/example.properties")
        chain = ChainSecretResolver(pairs, lambda lookup: "last")
        self.assertEqual(chain.resolve(SecretLookup("equals")), "sentinel=one=two")
        self.assertEqual(chain.resolve(SecretLookup("absent")), "last")
        broken = KeyValueSecretResolver(FIXTURES / "secrets/no-name.properties")
        with self.assertRaises(SecretError) as raised:
            resolve(ChainSecretResolver(broken, lambda lookup: "last"), SecretToken("absent"))
        self.assertIs(raised.exception.reason, SecretReason.RESOLVER_FAILED)


class Device(Exchange):
    """A driver in Python for a device with one monitor."""

    PATH = "/mgmt/tm/ltm/monitor/http/~Common~probe"

    verifies_tls = True  # the device is in this process

    def __init__(self):
        self.monitor = {"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}

    def send(self, request):
        if request.target == "/mgmt/tm/sys/version":
            fields = {"Version": {"description": "21.1.0.1"}, "Build": {"description": "0.0.26"}}
            return self.answer(200, {"entries": {"version": {"nestedStats": {"entries": fields}}}})
        if request.target == "/mgmt/tm/cm/device":
            return self.answer(200, {"items": [{"selfDevice": True, "machineId": "lab"}]})
        if request.target != self.PATH:
            return self.answer(404, {
                "code": 404, "apiError": 3, "message": "01020036:3: The requested Virtual Server (/Common/absent) was not found.",
            })
        return self.answer(200, self.monitor)

    @staticmethod
    def answer(status, body):
        return Response(status, (("Content-Type", "application/json"),), json.dumps(body).encode())


class DriverTest(unittest.TestCase):
    def test_a_driver_in_python_reads_and_keeps_its_exception(self):
        def route(device, template="/mgmt/tm/sys/version"):
            return Route(RestDriver(Connection.exchange(device)), template)

        self.assertEqual(route(Device()).get().status, 200)
        # An object that is not there is an answer, not a failure of the driver.
        absent = route(Device(), "/mgmt/tm/ltm/virtual/{resource-id}").get("/Common/absent")
        self.assertEqual(absent.status, 404)

        class Offline(Device):
            def send(self, request):
                raise ConnectionError(VALUE)

        with self.assertRaises(BigipError) as raised:
            route(Offline()).get()
        self.assertIsInstance(raised.exception.__cause__, ConnectionError)
        self.assertEqual(raised.exception.delivery, "maybe-delivered")
        self.assertNotIn(VALUE, str(raised.exception))


class ThreadTest(unittest.TestCase):
    def test_other_threads_continue_during_a_call_to_a_device(self):
        # The server is a thread of this program, and its handler closes each connection.
        # If the call stops the other threads, it gets no answer and ends at its timeout.
        with TCPServer(("127.0.0.1", 0), BaseRequestHandler) as server:
            Thread(target=server.serve_forever, daemon=True).start()
            driver = RestDriver(Connection.https(f"127.0.0.1:{server.server_address[1]}", "admin"))
            providers = Providers(credentials=lambda authority, account: "fixture")
            start = monotonic()
            with self.assertRaises(BigipError):
                Route(driver, "/mgmt/tm/sys/version", providers=providers).get()
            duration = monotonic() - start
            server.shutdown()
        self.assertLess(duration, 4)


class EstateTest(unittest.TestCase):
    def test_a_token_with_a_path_needs_a_source(self):
        manifest = json.loads(FIXTURE.read_text())["manifest"]
        virtual = next(item for item in manifest["objects"] if item["id"]["kind"] == "ltm/virtual")
        located = SecretToken("kv/shop/probe#password", source="vault")
        virtual["desired"]["password"] = located
        self.assertEqual(estate.secrets(manifest), {"east": (located,)})
        virtual["desired"]["password"] = SecretToken("kv/shop/probe#password")
        with self.assertRaisesRegex(InvalidError, "add a source to give a location"):
            estate.secrets(manifest)

    def test_a_rehearsal_asks_the_map_of_each_agent(self):
        document = json.loads(FIXTURE.read_text())
        manifest = document["manifest"]
        virtual = next(item for item in manifest["objects"] if item["id"]["kind"] == "ltm/virtual")

        def blockers(token, agents):
            virtual["desired"]["password"] = token
            fixture = estate.FixtureBackend(
                tuple(estate.ObservedObject(ObjectId(**row["id"]),
                                            estate._observation(row["observation"])) for row in document["observed"]),
                agents=agents,
            )
            target = estate.Estate(manifest, fixture)
            self.assertEqual(target.secrets(), {"east": (token,)})
            return [blocker.reason for blocker in target.check().blockers]

        known = {"east": SecretMap.loads(MAP)}
        self.assertEqual(blockers(PROBE, known), [])
        self.assertEqual(blockers(SecretToken("other"), None), [])
        refused, = blockers(SecretToken("other"), known)
        self.assertIn("the secret map has no secret other", refused)
        refused, = blockers(PROBE, {})
        self.assertIn("east has no secret map for checkout-probe", refused)


if __name__ == "__main__":
    unittest.main()
