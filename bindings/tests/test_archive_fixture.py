# SPDX-License-Identifier: MIT

"""One configuration gives the same objects from an SCF, a UCS and a QKView."""

import argparse
from pathlib import Path
import subprocess
import tarfile
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "fixtures/archive-objects.scf"
EXPECTED = """/Tenant/App/[2001:db8::10%0]:443
/Tenant/App/backend
/Tenant/App/policy
when HTTP_REQUEST { log local0. "archive fixture" }
/Tenant/App/192.0.2.21:8443
/Tenant/App/192.0.2.21:8443
/Tenant/App/192.0.2.21:8443
all_of
tcp
5
16
/Tenant/App/dns
A
A
/Tenant/App/edge:checkout
"""

# A loaded view gives the text of the catalogue fields. It does not give the members of a GTM pool in an archive.
LOADED = """2001:db8::10%0.443
/Tenant/App/backend
/Tenant/App/policy
when HTTP_REQUEST { log local0. "archive fixture" }
/Tenant/App/192.0.2.21:8443 /Tenant/App/192.0.2.21
all_of
tcp 5 16
gtm/wideip/a round-robin
gtm/pool/a round-robin
no rules
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--loaded", action="store_true", help="the client reads loaded views")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the fixture client command")
    with TemporaryDirectory() as work:
        for format_name in ("scf", "ucs", "qkview"):
            path = SOURCE
            if format_name != "scf":
                path = Path(work) / f"snapshot.{format_name}"
                with tarfile.open(path, "w:gz") as archive:
                    archive.add(SOURCE, arcname="config/bigip.conf")
            result = subprocess.run([*command, format_name, str(path)], text=True,
                                    stdout=subprocess.PIPE, check=True, timeout=180)
            omitted_rules = "unknown" if format_name == "qkview" else "present"
            if result.stdout != (LOADED if args.loaded else f"{EXPECTED}{omitted_rules}\n"):
                raise SystemExit(f"{format_name}: unexpected archive output:\n{result.stdout}")
            print(f"{format_name}: archive projections matched")


if __name__ == "__main__":
    main()
