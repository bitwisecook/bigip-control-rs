# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read a client SSL certificate and key path from an existing UCS archive.

    python certificate_path.py backup.ucs /Shop/checkout
    python certificate_path.py backup.ucs --check-fixture
    python certificate_path.py backup.ucs --check-links
"""

import sys
from collections.abc import Iterator

from bigip_control import Adaptor, ArchiveDriver, Connection, View
from bigip_control.errors import BigipError
from bigip_control.model.ltm import (
    ProfileClientSsl, ProfileClientSslCertKeyChain, ProfileClientSslCertKeyChainLinks,
    ProfileClientSslLinks, Virtual,
)
from bigip_control.model.sys import FileSslCert, FileSslKey

# These two paths go from a client SSL profile to the certificate and the key of each entry.
FOLLOW = ["profiles.cert_key_chain.cert", "profiles.cert_key_chain.key"]


def entries(view: View, name: str) -> Iterator[tuple[ProfileClientSsl, ProfileClientSslCertKeyChain]]:
    server = view.get(Virtual, name)
    if server is None:
        raise KeyError(name)
    # A virtual server can have many profiles. Use only the client SSL profiles, because they hold
    # the certificates for clients.
    for profile in server.profiles.of(ProfileClientSsl):
        # A profile can have more than one pair, for example one for RSA and one for ECDSA.
        for entry in profile.cert_key_chain.values():
            yield profile, entry


def report(view: View, name: str) -> None:
    for _, entry in entries(view, name):
        # Follow the links to the certificate and to the key. These steps use the view and read
        # nothing.
        certificate, key = entry.cert, entry.key
        if certificate is None or key is None:
            continue
        # Show the serial number. The library reads it from the certificate file.
        print("certificate", certificate.name, certificate.serial_number)
        # Compare the public key of the certificate with the public key of the key. A key with a
        # passphrase gives an error, because the archive does not show its public key.
        try:
            print("the pair matches" if certificate.matches(key) else "the pair does not match")
        except BigipError as error:
            print("no answer:", error.code)


def check_fixture(view: View) -> None:
    profile: ProfileClientSsl
    entry: ProfileClientSslCertKeyChain
    # The checkout virtual server has one profile with one pair, and the pair matches.
    (profile, entry), = entries(view, "/Shop/checkout")
    certificate: FileSslCert | None = entry.cert
    key: FileSslKey | None = entry.key
    assert certificate is not None and key is not None
    assert (profile.name, entry.name) == ("/Shop/shop-tls", "shop")
    assert (certificate.name, key.name) == ("/Shop/shop.crt", "/Shop/shop.key")
    assert certificate.serial_number == "4A0FC301" and certificate.matches(key)
    print(f"Client SSL: {profile.name}, entry {entry.name}")
    print(f"Pair matches: {certificate.name} and {key.name}")

    # This virtual server has a certificate and a key that are not a pair.
    (_, mismatch), = entries(view, "/Shop/mismatch")
    assert mismatch.cert is not None and mismatch.key is not None
    assert not mismatch.cert.matches(mismatch.key)
    print(f"Pair differs: {mismatch.cert.name} and {mismatch.key.name}")

    # The archive has no public key for this key. The answer is an error, and not "no match".
    (_, locked), = entries(view, "/Shop/locked")
    assert locked.cert is not None and locked.key is not None
    try:
        locked.cert.matches(locked.key)
    except BigipError as error:
        assert error.code == "bigip.view.not-readable"
        print(f"Pair unknown: {locked.key.name}; {error.code}")
    else:
        raise AssertionError("Expected the fixture to lack public-key evidence")


def check_links(view: View) -> None:
    # A link gives the name of its object, and the reason when the view does not have that object.
    (profile, entry), = entries(view, "/Shop/checkout")
    profile_links: ProfileClientSslLinks = profile.links
    parent = profile_links.defaults_from
    assert parent.name == "/Common/clientssl" and parent.reason == "not-loaded"
    print(f"Parent profile: {parent.name}; {parent.reason}")

    # The load followed these two links, so the view has both objects.
    entry_links: ProfileClientSslCertKeyChainLinks = entry.links
    assert entry_links.cert.reason is None and entry_links.key.reason is None
    assert entry_links.cert.get() == entry.cert and entry_links.key.get() == entry.key
    print(f"Entry certificate: {entry_links.cert.name}; loaded")
    print(f"Entry key: {entry_links.key.name}; loaded")
    # The profile has no chain certificate. The link tells this, and it is not an error.
    assert entry_links.chain.name is None and entry_links.chain.reason == "not-configured"
    print(f"Optional chain: {entry_links.chain.reason}")


def main(archive: str, selection: str) -> None:
    # Open the archive as a device. A live device uses the same steps after this one.
    driver = ArchiveDriver(Connection.file(archive), format="ucs")
    with Adaptor.open({"backup": driver}) as adaptor:
        # Load the virtual servers and all the objects on the two paths. This is the only step
        # that reads.
        view = adaptor.device("backup").load(Virtual, follow=FOLLOW)
        if selection == "--check-fixture":
            check_fixture(view)
        elif selection == "--check-links":
            check_links(view)
        else:
            try:
                report(view, selection)
            except KeyError:
                sys.exit(f"{archive} has no virtual server {selection}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: certificate_path.py ARCHIVE VIRTUAL_SERVER")
    main(*sys.argv[1:])
