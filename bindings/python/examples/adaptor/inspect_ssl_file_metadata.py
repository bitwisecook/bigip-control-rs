# SPDX-License-Identifier: MIT

"""Inspect saved TLS file metadata from a local configuration-only fixture."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import sys

CONFIGURATION = """
sys file ssl-cert /Common/reviewIssuer.crt {
    subject "CN=review-issuer.example.test"
    serial-number 21
}
sys file ssl-cert /Common/reviewLeaf.crt {
    subject "CN=review-leaf.example.test"
    serial-number 42
    expiration-date 1924992000
    revision 3
    issuer-cert /Common/reviewIssuer.crt
}
sys file ssl-key /Common/reviewMetadata.key {
    key-size 3072
}
"""


def read_metadata(device: Device) -> None:
    # The configuration has facts about the files, but not the files. It can show the serial
    # number, but it cannot show that the certificate and the key match.
    cert_key = device.key(sys.FileSslCert, "/Common/reviewLeaf.crt")
    key_record_key = device.key(sys.FileSslKey, "/Common/reviewMetadata.key")
    view = device.load(keys=[cert_key, key_record_key])
    cert = view.get(cert_key)
    record = view.get(key_record_key)
    assert isinstance(cert, sys.FileSslCert) and isinstance(record, sys.FileSslKey)
    assert (cert.subject, cert.serial_number, cert.revision) == ("CN=review-leaf.example.test", "42", 3)
    assert cert.not_after is not None and cert.not_after.isoformat() == "2031-01-01T00:00:00+00:00"
    assert record.key_size == 3072
    print(f"Certificate metadata: {cert.subject}, serial {cert.serial_number}, revision {cert.revision}")
    print(f"Reported expiry: {cert.not_after.isoformat()}")
    print(f"Key file metadata: recorded size {record.key_size} bits")


def read_issuer(device: Device) -> None:
    key = device.key(sys.FileSslCert, "/Common/reviewLeaf.crt")
    view = device.load(keys=[key])
    cert = view.get(key)
    links = cert.links
    assert isinstance(links, sys.FileSslCertLinks)
    # The certificate names its issuer. Load again and follow the link to read that certificate.
    configured = links.issuer_cert
    assert configured.name == "/Common/reviewIssuer.crt" and configured.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["issuer-cert"])
    followed_cert = followed_view.get(key)
    result = followed_cert.links.issuer_cert
    issuer = result.get()
    assert isinstance(issuer, sys.FileSslCert) and issuer.subject == "CN=review-issuer.example.test"
    print(f"Issuer metadata: {configured.name}, {configured.reason} before follow, {issuer.subject}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "tls-files.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            read_metadata(device)
            read_issuer(device)
