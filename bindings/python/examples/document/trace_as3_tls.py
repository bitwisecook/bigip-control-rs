# SPDX-License-Identifier: MIT

"""Follow both TLS sides of an AS3 HTTPS service without applying a declaration."""

import argparse
import json
from copy import deepcopy
from pathlib import Path

from bigip_control.document import DeviceLink, Document, as3

SERVICE = "/shop/web/service"
UPSTREAM = "/shop/web/upstream"


def require_https(document: Document) -> as3.ServiceHttps:
    assert not document.findings
    service = document.at(SERVICE)
    assert isinstance(service, as3.ServiceHttps)
    return service


def inspect_certificate(choice: as3.TlsServerCertificates) -> as3.Certificate:
    certificate = choice.certificate
    assert isinstance(certificate, as3.Certificate) and certificate.node.path == "/shop/web/certificate"
    # Go from the certificate back to the place that uses it.
    reference, = certificate.node.used_by
    assert reference.object is choice and reference.path == "/shop/web/tls/certificates/0/certificate"
    return certificate


def read_client_facing(service: as3.ServiceHttps) -> None:
    # "TLS server" is the side of the clients, where the device is the server.
    server = service.server_tls
    assert isinstance(server, as3.TlsServer) and server.node.path == "/shop/web/tls"
    choice, = server.certificates
    assert isinstance(choice, as3.TlsServerCertificates)
    certificate = inspect_certificate(choice)
    print(f"Client-facing TLS: {server.node.path} -> {certificate.node.path}")


def read_upstream(service: as3.ServiceHttps) -> None:
    # "TLS client" is the side of the pool, where the device is the client. It verifies the
    # certificate of the server.
    client = service.client_tls
    assert isinstance(client, as3.TlsClient) and client.node.path == UPSTREAM
    assert client.validate_certificate and client.server_name == "backend.example.test"
    authority = client.trust_ca
    assert isinstance(authority, DeviceLink) and authority.path == "/Common/upstream-root.crt"
    print(f"Upstream TLS: {client.node.path}; SNI {client.server_name}")


def trace_tls(source: Path) -> None:
    # Read the declaration from a file, and add the second side to it. The file does not change.
    data = json.loads(source.read_text(encoding="utf-8"))
    data["controls"].pop("archiveTimestamp")
    web = data["shop"]["web"]
    web["upstream"] = {
        "class": "TLS_Client",
        "serverName": "backend.example.test",
        "validateCertificate": True,
        "trustCA": {"bigip": "/Common/upstream-root.crt"},
    }
    web["service"]["clientTLS"] = "upstream"
    service = require_https(as3.parse(data, as3.Adc))
    read_client_facing(service)
    read_upstream(service)

    # Use a profile that is already on the device. The library then gives a reference and no
    # object.
    existing = deepcopy(data)
    existing["shop"]["web"]["service"]["clientTLS"] = {"bigip": "/Common/serverssl"}
    referenced_service = require_https(as3.parse(existing, as3.Adc))
    link = referenced_service.client_tls
    assert isinstance(link, DeviceLink) and link.path == "/Common/serverssl"
    assert link.kinds == ("ltm/profile/server-ssl",)
    print(f"Existing upstream profile reference: {link.path}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("declaration", type=Path, help="the checked-in fixtures/documents/as3.json fixture")
    trace_tls(parser.parse_args().declaration)
