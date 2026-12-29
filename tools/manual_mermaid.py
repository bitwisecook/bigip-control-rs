# SPDX-License-Identifier: MIT
"""Stage the pinned, self-contained Mermaid runtime for the HTML manuals."""

from hashlib import sha512
from io import BytesIO
import os
from pathlib import Path
import tarfile
from urllib.request import urlopen


DIRECTORY = "docs/design/mermaid"
PACKAGE = "https://registry.npmjs.org/@mermaid-js/tiny/-/tiny-12.4.1.tgz"
DIGEST = (
    "ec9fcfa872cd28cdc4952207ba19e619767e41c6bd380415b9b84abc00fee9177ef"
    "4e33b99d0813c7eaec38fd37264ea4534e121c3b183097c5842ff58b74340"
)
LIMIT = 1024 * 1024


def stage(site):
    """Copy the upstream script and its licence without extracting package paths."""
    cached = os.environ.get("BIGIP_DOCS_MERMAID_ARCHIVE")
    if cached:
        with Path(cached).open("rb") as source:
            data = source.read(LIMIT + 1)
    else:
        with urlopen(PACKAGE, timeout=30) as source:
            data = source.read(LIMIT + 1)
    if len(data) > LIMIT or sha512(data).hexdigest() != DIGEST:
        raise ValueError("The Mermaid Tiny archive does not match the pinned release")

    out = site / DIRECTORY
    out.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=BytesIO(data), mode="r:gz") as archive:
        for member, name in (("package/dist/mermaid.tiny.js", "mermaid.tiny.js"),
                             ("package/LICENSE", "LICENSE")):
            (out / name).write_bytes(archive.extractfile(member).read())
    (out / "render.js").write_bytes(Path(__file__).with_name("manual-mermaid.js").read_bytes())
