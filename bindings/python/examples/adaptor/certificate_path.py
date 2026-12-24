# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Show the certificate and the key of each client SSL profile of a virtual server.

The program reads a UCS archive. It does not connect to a device, and it changes nothing.

    python certificate_path.py backup.ucs /Shop/checkout
"""

import sys

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.errors import BigipError
from bigip_control.model import ltm

if len(sys.argv) != 3:
    sys.exit("usage: certificate_path.py ARCHIVE VIRTUAL_SERVER")
archive, name = sys.argv[1:]

# Open the archive as a device. A live device uses the same steps after this one.
driver = ArchiveDriver(Connection.file(archive), format="ucs")
device = Adaptor.open({"backup": driver}).device("backup")

# Load the virtual servers and all the objects on the two paths.
# This is the only step that reads. The steps after it use the view.
view = device.load(
    ltm.Virtual,
    follow=["profiles.cert_key_chain.cert", "profiles.cert_key_chain.key"],
)
server = view.get(ltm.Virtual, name)
if server is None:
    sys.exit(f"{archive} has no virtual server {name}")

# A virtual server can have many profiles, for example TCP and HTTP.
# Use only the client SSL profiles, because they hold the certificates for clients.
for profile in server.profiles.of(ltm.ProfileClientSsl):

    # A profile can have more than one pair, for example one for RSA and one for ECDSA.
    for entry in profile.cert_key_chain.values():
        # Follow the links to the certificate and to the key.
        certificate, key = entry.cert, entry.key
        if certificate is None or key is None:
            continue

        # Show the serial number. The library reads it from the certificate file.
        print("certificate", certificate.name, certificate.serial_number)

        # Compare the public key of the certificate with the public key of the key.
        # A key with a passphrase gives an error, because the archive does not show its public key.
        try:
            print("the pair matches" if certificate.matches(key) else "the pair does not match")
        except BigipError as error:
            print("no answer:", error.code)
