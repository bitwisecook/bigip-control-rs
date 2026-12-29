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

FOLLOW = ["profiles.cert_key_chain.cert", "profiles.cert_key_chain.key"]


def entries(view: View, name: str) -> Iterator[tuple[ProfileClientSsl, ProfileClientSslCertKeyChain]]:
    server = view.get(Virtual, name)
    if server is None:
        raise KeyError(name)
    for profile in server.profiles.of(ProfileClientSsl):
        for entry in profile.cert_key_chain.values():
            yield profile, entry


def report(view: View, name: str) -> None:
    for _, entry in entries(view, name):
        certificate, key = entry.cert, entry.key
        if certificate is None or key is None:
            continue
        print("certificate", certificate.name, certificate.serial_number)
        try:
            print("the pair matches" if certificate.matches(key) else "the pair does not match")
        except BigipError as error:
            print("no answer:", error.code)


def check_fixture(view: View) -> None:
    profile: ProfileClientSsl
    entry: ProfileClientSslCertKeyChain
    (profile, entry), = entries(view, "/Shop/checkout")
    certificate: FileSslCert | None = entry.cert
    key: FileSslKey | None = entry.key
    assert certificate is not None and key is not None
    assert (profile.name, entry.name) == ("/Shop/shop-tls", "shop")
    assert (certificate.name, key.name) == ("/Shop/shop.crt", "/Shop/shop.key")
    assert certificate.serial_number == "4A0FC301" and certificate.matches(key)
    print(f"Client SSL: {profile.name}, entry {entry.name}")
    print(f"Pair matches: {certificate.name} and {key.name}")

    (_, mismatch), = entries(view, "/Shop/mismatch")
    assert mismatch.cert is not None and mismatch.key is not None
    assert not mismatch.cert.matches(mismatch.key)
    print(f"Pair differs: {mismatch.cert.name} and {mismatch.key.name}")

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
    (profile, entry), = entries(view, "/Shop/checkout")
    profile_links: ProfileClientSslLinks = profile.links
    parent = profile_links.defaults_from
    assert parent.name == "/Common/clientssl" and parent.reason == "not-loaded"
    print(f"Parent profile: {parent.name}; {parent.reason}")

    entry_links: ProfileClientSslCertKeyChainLinks = entry.links
    assert entry_links.cert.reason is None and entry_links.key.reason is None
    assert entry_links.cert.get() == entry.cert and entry_links.key.get() == entry.key
    print(f"Entry certificate: {entry_links.cert.name}; loaded")
    print(f"Entry key: {entry_links.key.name}; loaded")
    assert entry_links.chain.name is None and entry_links.chain.reason == "not-configured"
    print(f"Optional chain: {entry_links.chain.reason}")


def main(archive: str, selection: str) -> None:
    driver = ArchiveDriver(Connection.file(archive), format="ucs")
    with Adaptor.open({"backup": driver}) as adaptor:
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
