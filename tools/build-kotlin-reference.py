# SPDX-License-Identifier: MIT

"""Generate the Kotlin reference using the Java API from the same checkout."""

import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]


def build(destination, gradle):
    java_sources = sorted(str(path) for path in (ROOT / "bindings/java/src").rglob("*.java"))
    with TemporaryDirectory(prefix="bigip-kotlin-docs-") as directory:
        work = Path(directory)
        classes = work / "java"
        classes.mkdir()
        sources = work / "sources.txt"
        sources.write_text("".join(f'"{source}"\n' for source in java_sources), encoding="utf-8")
        subprocess.run(["javac", "--release", "21", "-encoding", "UTF-8", "-d", str(classes),
                        f"@{sources}"], check=True)
        subprocess.run([gradle, "--no-daemon", "--max-workers=2",
                        "--project-cache-dir", str(work / "gradle"), "-p", str(ROOT / "tools/kotlin-docs"),
                        "dokkaGeneratePublicationHtml", f"-PbigipJavaClasses={classes}",
                        f"-PbigipDokkaWork={work / 'build'}",
                        f"-PbigipOutput={destination}"], check=True)
    for page in ("index.html", "bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-adaptor/index.html"):
        if not (destination / page).is_file():
            raise SystemExit(f"Missing Dokka entry point: {destination / page}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--gradle", default="gradle")
    args = parser.parse_args()
    build(args.destination.resolve(), args.gradle)
