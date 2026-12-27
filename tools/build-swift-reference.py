# SPDX-License-Identifier: MIT

"""Generate and merge the DocC references of the public Swift modules."""

import argparse
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
MODULES = ("BigipAdaptor", "BigipDriver", "BigipErrors", "BigipModel", "BigipSecret", "BigipTransport")


def build(destination, hosting_base):
    with TemporaryDirectory(prefix="bigip-swift-docs-") as directory:
        work = Path(directory)
        symbols = work / "symbols"
        symbols.mkdir()
        # Build the model and its public dependencies. SwiftPM's package-wide
        # extraction can also try to load the generated test runner module.
        subprocess.run(
            ["swift", "build", "--package-path", str(ROOT / "bindings/swift"),
             "--scratch-path", str(work / "build"), "--target", "BigipModel",
             "-Xswiftc", "-emit-symbol-graph", "-Xswiftc", "-emit-symbol-graph-dir",
             "-Xswiftc", str(symbols), "-Xswiftc", "-symbol-graph-minimum-access-level",
             "-Xswiftc", "public"],
            check=True,
        )
        graphs = sorted(symbols.glob("*.symbols.json"))
        archives = []
        for module in MODULES:
            sources = {path.name: path for path in graphs if
                       path.name == f"{module}.symbols.json" or path.name.startswith(f"{module}@")}
            if f"{module}.symbols.json" not in sources:
                raise SystemExit(f"SwiftPM did not generate the symbol graph for {module}")
            inputs = work / module
            inputs.mkdir()
            for name, path in sources.items():
                shutil.copyfile(path, inputs / name)
            archive = work / f"{module}.doccarchive"
            subprocess.run(["xcrun", "docc", "convert", "--additional-symbol-graph-dir", str(inputs),
                            "--no-transform-for-static-hosting", "--output-dir", str(archive)], check=True)
            archives.append(str(archive))
        combined = work / "combined.doccarchive"
        subprocess.run(["xcrun", "docc", "merge", *archives, "--synthesized-landing-page-name",
                        "BIG-IP Swift binding", "--output-path", str(combined)], check=True)
        subprocess.run(["xcrun", "docc", "process-archive", "transform-for-static-hosting",
                        str(combined), "--output-path", str(destination),
                        "--hosting-base-path", hosting_base], check=True)

    for name in ("", *(module.lower() for module in MODULES)):
        page = destination / "documentation" / name / "index.html"
        if not page.is_file():
            raise SystemExit(f"Missing DocC module entry point: {page}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--hosting-base-path", default="bigip-control-rs/swift-api")
    args = parser.parse_args()
    build(args.destination.resolve(), args.hosting_base_path)
