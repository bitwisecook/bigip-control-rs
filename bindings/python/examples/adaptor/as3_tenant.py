# SPDX-License-Identifier: MIT

"""Show what AS3 changes for one tenant, and deploy the tenant.

The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it changes
no object of the tenant. With --apply, it changes the device. Set BIGIP_HOST, BIGIP_USERNAME and
BIGIP_PASSWORD, then run:

    python as3_tenant.py declaration.json Shop [--apply]
"""

from os import environ
from pathlib import Path
import sys

from bigip_control import Adaptor, BigipError, Connection, Providers, RestDriver

if len(sys.argv) not in (3, 4):
    sys.exit("usage: as3_tenant.py DECLARATION TENANT [--apply]")
is_apply = sys.argv[3:] == ["--apply"]

# Read the declaration from the file. A secret must be a token, for example
# {"secret": "probe", "version": "1"}.
declaration = Path(sys.argv[1]).read_text()

# Open the device through HTTPS. The library asks for the password when it logs in.
# Always verify the certificate of a real device. Only the local test server has none.
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": RestDriver(connection)}, providers=providers).device("site")

try:
    # Make a transaction for one tenant. AS3 owns the full partition of the tenant.
    # The owner is the name of your application. No other owner can change the partition after this.
    change = device.as3_workload(declaration, sys.argv[2], owner="example-shop")

    # Compare the declaration with the device. AS3 changes no object of the tenant.
    # AS3 keeps a record of the comparison, so the account must have permission to change the device.
    change.compare()

    # Show each object that AS3 makes, changes or deletes.
    # AS3 deletes an object that is in the partition and not in the declaration.
    for review in change.tenant_reviews.values():
        print("AS3", review.version)
        for item in review.changes:
            # AS3 encrypts each secret again, so no comparison shows if a secret is another one.
            effect = "can't compare the secret of" if item.only_secrets else item.effect
            print(effect, item.kind, item.path, *item.properties)

    # Show the reasons that stop the change, and the steps without an undo.
    # A device that the laboratory did not test gives the code bigip.qualify.capability.
    preview = change.preview()
    for problem in preview.blockers:
        print(f"stopped: {problem.code}: {problem}")
    for step in preview.irreversible:
        print("no undo:", step["reason"])

    # Deploy the tenant. The library compares the stored declaration again before the request.
    # A change of a different program after the preview gives an error, and the device stays the same.
    if is_apply:
        print("committed:", change.commit().committed)
except BigipError as error:
    # A refusal of the device is an error with a code.
    sys.exit(f"{error.code}: {error}")
