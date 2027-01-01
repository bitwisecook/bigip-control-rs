# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Try the installed TLS audit API with public certificates and saved configuration."""

from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile


def main():
    fixtures = Path(__file__).resolve().parents[2] / "fixtures/tls"
    files = {
        "www.crt": "Common_d/certificate_d/:Common:www.crt_60405_1",
        "legacy.crt": "Common_d/certificate_d/:Common:legacy.crt_60405_1",
        "api.crt": "Shop_d/certificate_d/:Shop:api.crt_60405_1",
    }
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        saved = root / "saved.scf"
        saved.write_bytes((fixtures / "bigip.conf").read_bytes() + b"""
ltm profile client-ssl /Shop/unknown {
    defaults-from /Shop/unread-parent
}
""")
        archive = root / "saved.ucs"
        with tarfile.open(archive, "w:gz") as payload:
            payload.add(saved, "config/bigip.conf")
            for name, path in files.items():
                payload.add(fixtures / name, f"var/tmp/filestore_temp/files_d/{path}")
        subprocess.run([*sys.argv[1:], str(archive), str(saved)], check=True)
    print("TLS findings: owned bundle detail, unread SCF files and inherited profile states")


if __name__ == "__main__":
    main()
