"""Check the staged native reference paths in portable manuals."""
import json
from pathlib import Path
import runpy
import sys
import tarfile
import tempfile
import unittest
from urllib.parse import urlsplit
from unittest.mock import patch
import zipfile

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
builder = runpy.run_path(str(TOOLS / "build-binding-docs.py"))


class TestBindingManualPacks(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.site = self.root / "site"
        self.stage("index.html", "<main></main>")
        self.stage("style.css", "body {}")
        self.stage("source-revision.txt", "a" * 64 + "\n")
        self.stage("bindings/swift/README.html", "Swift manual")
        self.stage("bindings/kotlin/README.html", "Kotlin manual")

    def stage(self, name, content):
        path = self.site / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        return path

    def packs(self):
        output = self.root / "packs"
        manuals = builder["MANUALS"]
        with patch.dict(manuals, {language: manuals[language] for language in ("swift", "kotlin")}, clear=True):
            builder["pack_manuals"](self.site, output, False, False, False)
        return {language: output / f"bigip-control-manuals-{language}-{builder['VERSION']}.zip"
                for language in ("swift", "kotlin")}

    def test_authored_fallback_when_swift_entry_is_missing(self):
        self.stage("swift-api/js/index.js", "unreferenced")
        packs = self.packs()
        with zipfile.ZipFile(packs["swift"]) as archive:
            document = archive.read("index.html").decode()
            self.assertIn('href="bindings/swift/README.html"', document)
            self.assertNotIn("127.0.0.1", document)
            self.assertEqual(archive.read("source-revision.txt").decode(), "a" * 64 + "\n")
            self.assertFalse(any(name.startswith("swift-api/") for name in archive.namelist()))
        with zipfile.ZipFile(packs["kotlin"]) as archive:
            self.assertIn('href="bindings/kotlin/README.html"', archive.read("index.html").decode())
            self.assertNotIn("kotlin-api/index.html", archive.namelist())

    def test_mermaid_loads_only_on_diagram_pages_with_local_portable_assets(self):
        diagram = '<pre class="mermaid"><code>flowchart TD\n  a --&gt; b</code></pre>'
        page = self.site / "docs/design/layers.html"
        scripts = builder["mermaid_scripts"]
        self.assertEqual(scripts("<pre><code>example</code></pre>", page, self.site),
                         "<pre><code>example</code></pre>")
        self.stage("docs/design/layers.html", scripts(diagram, page, self.site))
        for name in ("mermaid.tiny.js", "render.js", "LICENSE"):
            self.stage(f"docs/design/mermaid/{name}", name)
        for pack in self.packs().values():
            with zipfile.ZipFile(pack) as archive:
                html = archive.read("docs/design/layers.html").decode()
                for name in ("mermaid.tiny.js", "render.js"):
                    self.assertIn(f'<script defer src="mermaid/{name}"></script>', html)
                    self.assertIn(f"docs/design/mermaid/{name}", archive.namelist())
                self.assertIn("docs/design/mermaid/LICENSE", archive.namelist())

    def test_docc_explicit_index_preserves_the_native_directory_route(self):
        html = ('<html><head><script src="/swift-api/js/index.js"></script></head>'
                '<body><div id="app"></div></body></html>')
        entry = self.stage("swift-api/documentation/index.html", html)
        child = self.stage("swift-api/documentation/bigipadaptor/device/index.html", html)

        route = builder["DOCC_DIRECTORY_ROUTE"]
        for _ in range(2):
            builder["normalise_docc_routes"](self.site / "swift-api")
        for page in (entry, child):
            self.assertEqual(page.read_text(), html.replace("<head>", f"<head>{route}"))

    def test_staged_swift_doc_rebases_only_the_pack(self):
        base = urlsplit(builder["SITE"]).path + "swift-api/"
        hosted = (
            f'<link rel="icon" href="{base}favicon.ico">'
            f'<script>var baseUrl = "{base}"</script>'
            f'<script src="{base}js/index.js?v=1"></script>'
            f'<a href="{base}documentation/#overview">Overview</a>'
        )
        self.stage("swift-api/documentation/index.html", hosted)
        child = self.stage("swift-api/documentation/module/index.html", hosted)
        self.stage("swift-api/js/index.js", "fixture script")
        self.stage("swift-api/data/documentation.json", '{"title":"Modules"}')
        kotlin = '<script src="scripts/main.js"></script>'
        self.stage("kotlin-api/index.html", kotlin)
        self.stage("kotlin-api/scripts/main.js", "fixture script")

        packs = self.packs()
        with zipfile.ZipFile(packs["swift"]) as archive:
            document = archive.read("index.html").decode()
            self.assertIn('href="bindings/swift/README.html"', document)
            self.assertIn("python3 -m http.server 8000 --bind 127.0.0.1", document)
            self.assertIn('href="swift-api/documentation/"', document)
            self.assertEqual(archive.read("swift-api/data/documentation.json"), b'{"title":"Modules"}')
            self.assertEqual(archive.read("swift-api/js/index.js"), b"fixture script")
            for name, prefix, overview in (("documentation/index.html", "../", "./"),
                                           ("documentation/module/index.html", "../../", "../")):
                entry = archive.read(f"swift-api/{name}").decode()
                self.assertIn(f'var baseUrl = new URL("{prefix}", window.location.href).pathname', entry)
                self.assertIn(f'src="{prefix}js/index.js?v=1"', entry)
                self.assertIn(f'href="{prefix}favicon.ico"', entry)
                self.assertIn("new URL(icon.getAttribute('href'), document.baseURI).href", entry)
                self.assertIn(f'href="{overview}#overview"', entry)
        self.assertEqual(child.read_text(), hosted)
        with zipfile.ZipFile(packs["kotlin"]) as archive:
            self.assertIn('href="bindings/kotlin/README.html"', archive.read("index.html").decode())
            self.assertEqual(archive.read("kotlin-api/index.html").decode(), kotlin)
            self.assertEqual(archive.read("kotlin-api/scripts/main.js"), b"fixture script")


    def test_hosted_glossary_link_is_local_only_when_the_pack_contains_the_glossary(self):
        glossary = "python-api/glossary.html"
        hosted = f"{builder['SITE']}{glossary}?from=go#term-Journal"
        partner = f"https://example.org/{glossary}#term-Journal"
        html = (f'<a href="{hosted}" title="Journal definition">Journal</a>'
                f'<a href="{partner}">External glossary</a>')
        entry = "go-api/adaptor/native/index.html"
        source = self.stage(entry, html)
        self.stage(glossary, '<dt id="term-Journal">Journal</dt>')
        manuals = builder["MANUALS"]

        for include in (False, True):
            with self.subTest(include=include):
                output = self.root / str(include)
                with patch.dict(manuals, {"go": manuals["go"]}, clear=True):
                    builder["pack_manuals"](self.site, output, include, False, True)
                package = output / f"bigip-control-manuals-go-{builder['VERSION']}.zip"
                with zipfile.ZipFile(package) as archive:
                    self.assertEqual(glossary in archive.namelist(), include)
                    link = f"../../../{glossary}?from=go#term-Journal" if include else hosted
                    self.assertEqual(archive.read(entry).decode(), html.replace(hosted, link))
                self.assertEqual(source.read_text(), html)

    def test_kotlin_dokka_uses_one_navigation_payload_without_fetch(self):
        landing = '<script src="scripts/navigation-loader.js"></script><div id="sideMenu"></div>'
        nested = '<script src="../scripts/navigation-loader.js"></script><div id="sideMenu"></div>'
        self.stage("kotlin-api/index.html", landing)
        self.stage("kotlin-api/module/member.html", nested)
        html = '<a class="toc--link" href="/module/member.html">Méthode "status"</a>'
        navigation = self.stage("kotlin-api/navigation.html", html)
        loader_source = (
            "fetch(pathToRoot + 'navigation.html')\n"
            "      .then((response) => response.text())\n"
            "      .then((tocHTML) => { renderToc(tocHTML); initTocLinks(); });"
        )
        loader = self.stage("kotlin-api/scripts/navigation-loader.js", loader_source)

        pack = self.packs()["kotlin"]
        with zipfile.ZipFile(pack) as archive:
            document = archive.read("index.html").decode()
            self.assertIn('href="bindings/kotlin/README.html"', document)
            self.assertEqual(archive.read("kotlin-api/index.html").decode(), landing)
            self.assertEqual(archive.read("kotlin-api/module/member.html").decode(), nested)
            script = archive.read("kotlin-api/scripts/navigation-loader.js").decode()
            self.assertEqual(
                script,
                f"Promise.resolve({json.dumps(html)})\n"
                "      .then((tocHTML) => { renderToc(tocHTML); initTocLinks(); });",
            )
            self.assertNotIn("kotlin-api/navigation.html", archive.namelist())
        self.assertEqual(loader.read_text(), loader_source)
        self.assertEqual(navigation.read_text(), html)

    def test_swift_archive_requires_native_assets(self):
        swift = runpy.run_path(str(TOOLS / "build-swift-reference.py"))
        html = (
            '<script src="/manual/swift-api/js/index.js"></script>'
            '<link rel="stylesheet" href="/manual/swift-api/css/index.css">'
        )
        files = {
            "documentation/index.html": html,
            "data/documentation.json": "{}",
            "index/index.json": "{}",
            "js/index.js": "void 0;",
            "css/index.css": "body {}",
        }
        topics = [module.lower() for module in swift["MODULES"]]
        topics.extend(f"bigipadaptor/{guide}" for guide in swift["GUIDES"])
        for name in topics:
            files[f"documentation/{name}/index.html"] = html
            files[f"data/documentation/{name}.json"] = "{}"
        for name, contents in files.items():
            self.stage(name, contents)
        packed = self.root / "swift-api.tar.gz"
        for excluded in (
            "index/index.json",
            "js/index.js",
            "data/documentation/bigipadaptor/estate.json",
            "data/documentation/bigipapplication.json",
            "documentation/bigipestate/index.html",
            None,
        ):
            with self.subTest(excluded=excluded):
                with tarfile.open(packed, "w:gz") as archive:
                    for path in sorted(files.keys() - {excluded}):
                        archive.add(self.site / path, arcname=f"./{path}")
                if excluded is None:
                    swift["verify_archive"](packed, "manual/swift-api")
                else:
                    with self.assertRaises(ValueError) as error:
                        swift["verify_archive"](packed, "manual/swift-api")
                    self.assertIn(excluded, str(error.exception))
        packed.write_bytes(packed.read_bytes()[:-8])
        with self.assertRaises(EOFError):
            swift["verify_archive"](packed, "manual/swift-api")



if __name__ == "__main__":
    unittest.main()
