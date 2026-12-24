# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Write backup.ucs from the files of this folder. The same files give the same bytes."""

import gzip
import io
import tarfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
STORE = "var/tmp/filestore_temp/files_d/Shop_d"
MEMBERS = {
    "config/ucs_version": b"21.1.0",
    "config/bigip.conf": (HERE / "bigip.conf").read_bytes(),
    f"{STORE}/certificate_d/:Shop:shop.crt_1_1": (HERE / "shop.crt").read_bytes(),
    f"{STORE}/certificate_d/:Shop:old.crt_1_1": (HERE / "old.crt").read_bytes(),
    f"{STORE}/certificate_key_d/:Shop:shop.key_1_1": (HERE / "shop.key").read_bytes(),
    f"{STORE}/certificate_key_d/:Shop:locked.key_1_1": (HERE / "locked.key").read_bytes(),
}

archive = io.BytesIO()
with tarfile.open(fileobj=archive, mode="w", format=tarfile.USTAR_FORMAT) as tar:
    for name, data in MEMBERS.items():
        member = tarfile.TarInfo(name)
        member.size = len(data)
        member.mode = 0o600
        tar.addfile(member, io.BytesIO(data))
(HERE / "backup.ucs").write_bytes(gzip.compress(archive.getvalue(), mtime=0))
