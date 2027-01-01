# SPDX-License-Identifier: MIT

"""Generate and merge the DocC references of the public Swift modules."""

import argparse
import gzip
from html.parser import HTMLParser
from io import SEEK_END
from pathlib import Path
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
from urllib.parse import unquote, urljoin, urlsplit

ROOT = Path(__file__).resolve().parents[1]
MODULES = (
    "BigipAdaptor", "BigipApplication", "BigipDriver", "BigipErrors",
    "BigipDocument", "BigipEstate", "BigipModel", "BigipSecret", "BigipTransport",
)
SYMBOL_TARGETS = ("BigipModel", "BigipDocument", "BigipApplication", "BigipEstate")
GUIDES = ("gettingstarted", "estate", "workloads", "onboarding", "encrypteducstransfers", "connectionlookups", "persistencecounts", "logevidence",
          "rrdhistory", "rawrrdexport", "projectedinventory", "restinspection")
TOPICS = (
    *(module.lower() for module in MODULES),
    *(f"bigipadaptor/{guide}" for guide in GUIDES),
    "bigipadaptor/bigipdriver/restdriver/lookupconnections(_:providers:)",
    "bigipadaptor/bigipdriver/restdriver/inspect(_:route:parameters:query:providers:)",
    "bigipadaptor/device/persistencecount(_:)",
    "bigipadaptor/inventorysnapshot/search(_:)",
    "bigipadaptor/tlsrollout/verify(_:inventory:handshakes:now:)",
    "bigipadaptor/tlsrollout/observeserving(_:path:endpoint:capem:timeout:attribute:)",
    "bigipadaptor/tlsrollout/servingtrustrevision(capem:)",
    "bigipadaptor/tlsrollout/attribution",
    "bigiptransport/inspecttls",
    "bigiptransport/probehttp",
    "bigiptransport/httpprobe/observe(_:)",
    "bigiptransport/httpprobe/observeblocking(_:)",
)


def build(destination, hosting_base):
    with TemporaryDirectory(prefix="bigip-swift-docs-") as directory:
        work = Path(directory)
        symbols = work / "symbols"
        symbols.mkdir()
        # Build each top-level library and its dependencies. SwiftPM's
        # package-wide extraction can also try to load the test runner.
        package = ROOT / "bindings/swift"
        for target in SYMBOL_TARGETS:
            subprocess.run(
                ["swift", "build", "--package-path", str(package),
                 "--scratch-path", str(work / "build"), "--target", target,
                 "-Xswiftc", "-emit-extension-block-symbols",
                 "-Xswiftc", "-emit-symbol-graph", "-Xswiftc", "-emit-symbol-graph-dir",
                 "-Xswiftc", str(symbols), "-Xswiftc", "-symbol-graph-minimum-access-level",
                 "-Xswiftc", "public", "-Xswiftc", "-emit-extension-block-symbols"],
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
            catalogue = package / "Sources" / module / f"{module}.docc"
            articles = [str(catalogue)] if catalogue.is_dir() else []
            subprocess.run(["xcrun", "docc", "convert", *articles, "--additional-symbol-graph-dir", str(inputs),
                            "--no-transform-for-static-hosting", "--output-dir", str(archive)],
                           cwd=inputs, check=True)
            archives.append(str(archive))
        combined = work / "combined.doccarchive"
        subprocess.run(["xcrun", "docc", "merge", *archives, "--synthesized-landing-page-name",
                        "BIG-IP Swift binding", "--output-path", str(combined)], check=True)
        subprocess.run(["xcrun", "docc", "process-archive", "transform-for-static-hosting",
                        str(combined), "--output-path", str(destination),
                        "--hosting-base-path", hosting_base], check=True)

    for name in ("", *TOPICS):
        page = destination / "documentation" / name / "index.html"
        if not page.is_file():
            raise SystemExit(f"Missing DocC module entry point: {page}")


class PageAssets(HTMLParser):
    def __init__(self):
        super().__init__()
        self.scripts = set()
        self.styles = set()

    def handle_starttag(self, tag, attributes):
        attributes = dict(attributes)
        if tag == "script" and attributes.get("src"):
            self.scripts.add(attributes["src"])
        if tag == "link" and attributes.get("rel") == "stylesheet" and attributes.get("href"):
            self.styles.add(attributes["href"])


def verify_archive(path, hosting_base):
    prefix = f"/{hosting_base.strip('/')}/"
    with gzip.open(path) as stream, tarfile.open(fileobj=stream, mode="r:") as archive:
        files = {
            member.name.removeprefix("./"): member
            for member in archive
            if member.isfile() and member.size
        }
        pages = ["documentation/index.html", *(f"documentation/{module}/index.html" for module in TOPICS)]
        required = {
            *pages, "index/index.json", "data/documentation.json",
            *(f"data/documentation/{module}.json" for module in TOPICS),
        }
        if missing := required - files.keys():
            raise ValueError(f"Missing DocC archive members: {', '.join(sorted(missing))}")
        for page in pages:
            reader = archive.extractfile(files[page])
            with reader:
                assets = PageAssets()
                assets.feed(reader.read().decode())
            if not assets.scripts or not assets.styles:
                raise ValueError(f"Missing native script or stylesheet on {page}")
            for asset in sorted(assets.scripts | assets.styles):
                url = urlsplit(urljoin(f"https://docc.invalid{prefix}{page}", asset))
                if url.netloc != "docc.invalid" or not url.path.startswith(prefix):
                    raise ValueError(f"Unexpected DocC asset URL: {asset}")
                if unquote(url.path.removeprefix(prefix)) not in files:
                    raise ValueError(f"Missing DocC asset: {asset}")
        # A tar reader can stop at its end marker before reading the gzip checksum.
        stream.seek(0, SEEK_END)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--hosting-base-path", default="bigip-control-rs/swift-api")
    parser.add_argument("--check-archive", action="store_true")
    args = parser.parse_args()
    if args.check_archive:
        try:
            verify_archive(args.destination, args.hosting_base_path)
        except (OSError, EOFError, ValueError, tarfile.TarError) as error:
            parser.exit(1, f"Swift reference archive: {error}\n")
    else:
        build(args.destination.resolve(), args.hosting_base_path)
