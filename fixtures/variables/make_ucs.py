# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Write backup.ucs from the files of this folder. The same files give the same bytes."""

import gzip
import io
import tarfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MEMBERS = {
    "config/ucs_version": b"21.1.0",
    "config/bigip.conf": b"ltm pool /Common/web { }\n",
    "config/BigDB.dat": (HERE / "BigDB.dat").read_bytes(),
}

archive = io.BytesIO()
with tarfile.open(fileobj=archive, mode="w", format=tarfile.USTAR_FORMAT) as tar:
    for name, data in MEMBERS.items():
        member = tarfile.TarInfo(name)
        member.size = len(data)
        member.mode = 0o600
        tar.addfile(member, io.BytesIO(data))
(HERE / "backup.ucs").write_bytes(gzip.compress(archive.getvalue(), mtime=0))
