# SPDX-License-Identifier: MIT

"""Render the field reference pages of the archive drivers."""

from html import escape
from pathlib import Path
import tomllib

from manual_examples import example_block, highlighted_code
from render_rest_usage import native_example_setup, reference_slug

FORMATS = {
    "scf": ("SCF", "A single configuration file that contains text."),
    "ucs": ("UCS", "The configuration files in a UCS archive. The browser must have decrypted bytes."),
    "qkview": ("QKView", "The configuration files in a QKView. If a field is missing, its value can be unknown."),
}
FIELDS = {
    "virtual": ("Virtual server", {
        "destination": "Address and port of the listener, with the route domain if there is one.",
        "pool": "Full path of the default pool.",
        "rule_paths": "Full paths of the attached iRules, in order.",
    }),
    "pool": ("Pool", {
        "members": "Names of the pool members.",
        "member_endpoints": "Names of the pool members, with the endpoint of each resolved member.",
        "monitor_policy": "Mode of the monitor policy, links to the monitors, and the quorum if there is one.",
    }),
    "monitor": ("Monitor", {
        "type": "Type of the monitor.",
        "interval": "Time between probes, in seconds.",
        "timeout": "Time until the monitor marks a failure, in seconds.",
    }),
    "rule": ("iRule", {"source": "Tcl source of the iRule."}),
    "dns_pool": ("DNS pool", {
        "members": "Names of the DNS pool members.",
        "record_type": "DNS record type of the pool.",
    }),
    "wide_ip": ("Wide IP", {
        "pools": "Full paths of the DNS pools of the wide IP.",
        "record_type": "DNS record type of the wide IP.",
    }),
}

FIXTURE = "fixtures/archive-objects.scf"
BROWSER = "WebAssembly"
PROGRAMS = {
    "Rust": ("crates/control/examples/archive_topology.rs",
             "cargo run --locked -p bigip-control --example archive_topology --"),
    "C": ("bindings/c/examples/adaptor/archive.c", "./c_archive"),
    "C++": ("bindings/cpp/examples/adaptor/archive.cpp", "./cpp_archive"),
    "Java": ("bindings/java/examples/adaptor/BigipArchive.java",
             "java --enable-native-access=ALL-UNNAMED -Djava.library.path=target/inspect-java/jni "
             "-cp target/inspect-java/classes bindings/java/examples/adaptor/BigipArchive.java"),
    "JavaScript": ("bindings/js/examples/adaptor/archive.mjs", "node bindings/js/examples/adaptor/archive.mjs"),
    "TypeScript": ("bindings/js/examples/adaptor/archive.mts", "npx tsx bindings/js/examples/adaptor/archive.mts"),
    "Ruby": ("bindings/ruby/examples/adaptor/archive.rb", "ruby -I bindings/ruby/lib bindings/ruby/examples/adaptor/archive.rb"),
    "Python": ("bindings/python/examples/adaptor/archive.py", "python bindings/python/examples/adaptor/archive.py"),
    "Go": ("bindings/go/examples/adaptor/archive/main.go", "go run ./adaptor/archive"),
    "Tcl": ("bindings/tcl/examples/adaptor/archive.tcl", "tclsh bindings/tcl/examples/adaptor/archive.tcl"),
}

API = {
    "Rust": ("Rust API for ArchiveDriver::open", "bigip_control/archive/struct.ArchiveDriver", "method.open"),
    "C": ("C API for bigip_archive_read_object", "adaptor_8h", "archive_read_c"),
    "C++": ("C++ API for Archive::read", "classbigip_1_1Archive", "archive_read_cpp"),
    "Java": ("Java API for Archive.open", "io/github/bitwisecook/bigip/adaptor/Archive", "open(java.nio.file.Path,io.github.bitwisecook.bigip.adaptor.Archive.Format)"),
    "JavaScript": ("JavaScript API for ArchiveDriver", "ArchiveDriver", ""),
    "TypeScript": ("TypeScript API for ArchiveDriver", "classes/ArchiveDriver", ""),
    "Ruby": ("Ruby API for ArchiveAdaptor", "BigIP/ArchiveAdaptor", ""),
    "Go": ("Go API for adaptor.New", "adaptor/Adaptor", "New"),
    BROWSER: ("Browser archive API", "index", "read-a-topology-snapshot"),
}


def language_slug(language):
    return "wasm" if language == BROWSER else reference_slug(language)


def archive_api(language, format_name):
    if language == "Python":
        name = FORMATS[format_name][0]
        return (f"Python API for {name}", f"bigip_control.transport.{name}", "")
    if language == "Tcl":
        name = FORMATS[format_name][0]
        return (f"TclOO API for {name}", name, "")
    return API[language]


def archive_example(root, language, format_name):
    if language == BROWSER:
        directory = root / "bindings/wasm/examples/adaptor"
        program = (directory / "archive.mjs").read_text(encoding="utf-8")
        page = (directory / "archive.html").read_text(encoding="utf-8").replace(
            f'value="{format_name}"', f'value="{format_name}" selected')
        return (
            "<h2>Read a saved snapshot in the browser</h2>"
            "<p>Install the WebAssembly package from the bundle with "
            "<code>npm install /path/to/wasm-package.tgz</code>. Save these files as "
            "<code>archive.mjs</code> and <code>index.html</code>. Serve the page with a bundler, "
            "for example <code>npx vite</code>. Then select the snapshot file.</p>"
            + example_block("JavaScript", program, anchor=language_slug(language))
            + "<h3>HTML</h3>" + highlighted_code("HTML", page)
        )
    source, runner = PROGRAMS[language]
    setup = native_example_setup(language, source, runner.split()[0])
    path = FIXTURE if format_name == "scf" else f"/path/to/snapshot.{format_name}"
    if language in {"Go", "Ruby", "JavaScript", "TypeScript"}:
        setup = (
            'make setup\ncargo build --locked --bin bigip-control-bridge\n'
            'export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"\n'
        )
    if language == "Go":
        setup += "cd bindings/go/examples\n"
        if format_name == "scf":
            path = "../../../fixtures/archive-objects.scf"
    elif language == "Tcl":
        setup = 'make tcl\nexport BIGIP_TCL_PACKAGE_DIR="$PWD/dist/tcl"\n'
    elif language == "Rust":
        setup = "make setup\n"
    elif language == "Python":
        setup = "make setup\npython -m pip install ./bindings/python\n"
    command = f"{setup}{runner} {format_name} {path}"
    return (
        "<h2>Read a saved snapshot</h2><p>Start at the repository root. The script uses the objects "
        "in <code>/Tenant/App</code> of the sample SCF. For a different snapshot, change the folder and the "
        "names in the script.</p>"
        f"<pre><code>{escape(command)}</code></pre>"
        + example_block(language, (root / source).read_text(encoding="utf-8"), anchor=language_slug(language))
    )


def archive_inventory(root):
    settings = tomllib.loads((root / "bindings/coverage.toml").read_text(encoding="utf-8"))
    projections = settings["archive_projections"]
    if {kind: set(fields) for kind, fields in projections.items()} != {
        kind: set(fields) for kind, (_, fields) in FIELDS.items()
    }:
        raise ValueError("Update the archive property descriptions to match the inventory")
    items = {
        f"archive:{name}{suffix}"
        for name in FORMATS
        for suffix in ("", *(f":{kind}.{field}" for kind, fields in projections.items() for field in fields))
    }
    if items != set(settings["proof_groups"]["archive_topology"]):
        raise ValueError("Archive manual and proof inventory differ")
    return projections


def render(root: Path, language, page):
    projections = archive_inventory(root)
    parent = "../catalogue.html" if language != BROWSER else "../../../bindings/wasm/README.html"
    page("archive/index.html", "Read-only archive drivers",
         '<p>These drivers read a saved snapshot. They do not connect to a device.</p><ul>' +
         "".join(f'<li><a href="{name}/index.html">{title}</a></li>' for name, (title, _) in FORMATS.items()) +
         "</ul>", parent)
    for name, (format_title, introduction) in FORMATS.items():
        example = archive_example(root, language, name)
        api = archive_api(language, name)
        fields = ""
        for kind, members in projections.items():
            label, descriptions = FIELDS[kind]
            fields += f"<h2>{label}</h2><ul>"
            for field in members:
                title = f"{format_title} {label} · {field}"
                route = f"{kind}/{field}.html"
                fields += f'<li><a href="{route}">{field}</a></li>'
                caveat = "If the snapshot does not prove a field, its value is unknown. A known empty collection contains zero items."
                page(f"archive/{name}/{route}", title,
                     f"<p>{descriptions[field]}</p><p>{caveat}</p>{example}", "../index.html", api)
            fields += "</ul>"
        page(f"archive/{name}/index.html", f"{format_title} configuration",
             f"<p>{introduction}</p>{fields}{example}", "../index.html", api)
