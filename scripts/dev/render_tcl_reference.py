# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render shared reference pages from the public endpoint and topic inventories."""

from collections import defaultdict
import gzip
from hashlib import sha256
from html import escape
import json
from pathlib import Path
import re
from shlex import join
from textwrap import indent
import tomllib
from urllib.parse import urldefrag, urljoin

import render_archive_reference as archive
import render_rest_usage as usage
from manual_examples import REST_ENV, example_block, go_client, go_program, python_driver, tcl_read

from wrapper_catalogue import TMSH, TMSH_READS, rest_routes, route_methods, tmsh_topics

MANAGED_REFERENCE_LANGUAGES = ("Tcl", "Go", "Python")
REST_REFERENCE_LANGUAGES = (*MANAGED_REFERENCE_LANGUAGES, *usage.INSPECTION_PROGRAMS)

TCP_MONITOR_ROUTE = "/mgmt/tm/ltm/monitor/tcp/{resource-id}"
MONITOR_EXAMPLES = {
    "Go": ("go/monitor-timing/main.go", "go run ./monitor-timing"),
    "Python": ("python_monitor_timing.py", "python python_monitor_timing.py"),
    "Tcl": ("tcl_monitor_timing.tcl", "tclsh tcl_monitor_timing.tcl"),
}
POOL_ROUTE = "/mgmt/tm/ltm/pool/{resource-id}"
POOL_MEMBERS_ROUTE = f"{POOL_ROUTE}/members"
POOL_EXAMPLES = {
    "Go": ("go/pool-members/main.go", "go run ./pool-members"),
    "Python": ("python_pool_members.py", "python python_pool_members.py"),
    "Tcl": ("tcl_pool_members.tcl", "tclsh tcl_pool_members.tcl"),
}

VIRTUAL_ROUTE = "/mgmt/tm/ltm/virtual/{resource-id}"
VIRTUAL_EXAMPLES = {
    "Go": ("go/virtual-configuration/main.go", "go run ./virtual-configuration"),
    "Python": ("python_virtual_configuration.py", "python python_virtual_configuration.py"),
    "Tcl": ("tcl_virtual_configuration.tcl", "tclsh tcl_virtual_configuration.tcl"),
}

REST_READS = {
    "/mgmt/tm/ltm/rule/{resource-id}": ("rule", "source"),
}
METHODS = {
    "GET": "Read the resource or collection.",
    "HEAD": "Read response headers.",
    "OPTIONS": "Inspect the methods the endpoint advertises.",
    "POST": "Submit a creation request or a route-specific action.",
    "PUT": "Replace the resource using the endpoint's full request shape.",
    "PATCH": "Modify fields on an existing resource.",
    "DELETE": "Remove the resource when the endpoint permits it.",
}
OBJECTS = {
    "monitor": ("Monitor", "LTM", "TCP interval and timeout, with the monitor type available from configuration."),
    "pool": ("Pool", "LTM", "Backend members and monitor policy through the managed REST, tmsh and configuration drivers."),
    "rule": ("iRule", "LTM", "Source text exposed as the managed source field."),
    "virtual": ("Virtual server", "LTM", "Destination, default pool and configured iRule attachments."),
    "profile": ("Profile", "LTM", "Estate identity. A managed profile observation is unqualified."),
    "firewall_policy": ("Firewall policy", "AFM", "Borrowed estate dependency. A managed firewall observation is unqualified."),
    "waf_policy": ("WAF policy", "Advanced WAF", "Borrowed estate dependency. A managed WAF observation is unqualified."),
    "dns_server_virtual": ("DNS server virtual", "GTM", "Connects a DNS serving member to an LTM listener in the estate plan."),
    "dns_pool": ("DNS pool", "GTM", "Archive projections can expose record type and members. The planner uses DNS server virtual dependencies."),
    "wide_ip": ("Wide IP", "GTM", "Archive projections can expose record type and pools. An A Wide IP is the estate publication step."),
}


def link(href, title):
    return f'<a href="{escape(href, quote=True)}">{escape(title)}</a>'


def listing(entries):
    return "<ul>" + "".join(f"<li>{entry}</li>" for entry in entries) + "</ul>"


def identifier(value):
    name = re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-")[:75]
    return f"{name}-{sha256(value.encode()).hexdigest()[:10]}"



# Python projects supported fields onto bound objects. Keep the low-level
# observation API available for callers that need revision or read state.
PYTHON_OBJECTS = {
    "virtual": ("virtual_server", ("destination", "pool", "rules")),
    "pool": ("pool", ("members", "monitor_policy")),
    "rule": ("rule", ("source",)),
    "monitor": ("monitor", ("interval", "timeout")),
}


def python_read_program(kind, fields, *, ssh):
    method, _ = PYTHON_OBJECTS[kind]
    properties = {
        "pool": "pool = obj.pool\nprint(pool.path if pool is not None else None)\n",
        "rule_paths": "print([rule.path for rule in obj.rules])\n",
    }
    return (
        "import os\nfrom f5orchestrator import adaptor, drivers\n\n"
        f"appliance = adaptor.Adaptor(driver={python_driver(ssh=ssh)})\n"
        f'obj = appliance.{method}("/Common/example")\n'
        + "".join(properties.get(field, f"print(obj.{field})\n") for field in fields.split())
    )


def tcl_read_properties(fields):
    statements = {
        "destination": "puts [[$obj destination] text]",
        "pool": 'set pool [$obj pool]\nif {$pool ne {}} {puts [$pool path]}',
        "rule_paths": "puts [lmap rule [$obj rules] {$rule path}]",
        "members": "puts [lmap endpoint [$obj destinations] {$endpoint text}]",
        "monitor_policy": "puts [[$obj monitor_policy] mode]",
    }
    return "\n".join(statements.get(field, f"puts [$obj {field}]") for field in fields.split())


def go_managed_reads(fields):
    methods = {
        "destination": ("Destination", "value.String()"),
        "pool": ("Pool", 'if value != nil { result["pool"] = value.ID() }'),
        "rule_paths": ("Rules", "value"),
        "source": ("Source", "value"),
        "members": ("Members", "value"),
        "monitor_policy": ("MonitorPolicy", "value"),
        "interval": ("Interval", "value"),
        "timeout": ("Timeout", "value"),
        "record_type": ("RecordType", "value"),
        "member_names": ("MemberNames", "value"),
        "pools": ("Pools", "value"),
    }
    lines = []
    for field in fields.split():
        method, value = methods[field]
        if field in {"rule_paths", "pools"}:
            body = ('paths := make([]bigip.ObjectPath, 0, len(value))\n'
                    '\tfor _, target := range value { paths = append(paths, target.Path()) }\n'
                    f'\tresult["{field}"] = paths')
        elif field == "pool":
            body = value
        else:
            body = f'result["{field}"] = {value}'
        lines.append(f'if value, err := obj.{method}(ctx); err != nil {{\n'
                     '\tlog.Fatal(err)\n'
                     '} else {\n'
                     f'\t{body}\n'
                     '}')
    return "\n".join(lines)


def read_programs(kind, fields, *, ssh):
    method, _ = PYTHON_OBJECTS[kind]
    go_method = "VirtualServer" if kind == "virtual" else kind.title()
    return {
        "Tcl": tcl_read(f"set obj [$adaptor {method} /Common/example]\n" + tcl_read_properties(fields), ssh=ssh),
        "Go": go_client(
            'ctx := context.Background()\n'
            'appliance := client.Adaptor("east", driver)\n'
            f'obj, err := appliance.{go_method}("/Common/example")\n'
            'if err != nil {\n\tlog.Fatal(err)\n}\n'
            'result := map[string]any{"object": obj.ID()}\n'
            + go_managed_reads(fields), ssh=ssh,
        ),
        "Python": python_read_program(kind, fields, ssh=ssh),
    }


def read_example(language, kind, fields, *, ssh, anchor=None):
    programs = read_programs(kind, fields, ssh=ssh)
    inputs = REST_ENV
    if ssh:
        inputs += " Set BIGIP_KNOWN_HOSTS to your OpenSSH known-hosts file."
    return f"<p>{inputs}</p>" + example_block(language, programs[language], anchor=anchor)


def pool_example(root, language, *, configuration):
    source, command = POOL_EXAMPLES[language]
    arguments = " /Common/backend" + (" --with-monitor" if configuration else "")
    if language == "Go":
        setup = "Run from the Go examples module."
    else:
        setup = f"Save the script as {source}."
    details = (
        "The adaptor rechecks the pool generation and monitor policy around the paged member read."
        if configuration else
        "The adaptor verifies the complete member collection and keeps unresolved member names."
    )
    return (
        f"<p>{REST_ENV} {setup} {details}</p>"
        f"<p><code>{escape(command + arguments)}</code></p>"
        + example_block(language, (root / "wrapper/examples" / source).read_text(encoding="utf-8"),
                        anchor=f"managed-{language.lower()}")
    )


def monitor_example(root, language):
    source, command = MONITOR_EXAMPLES[language]
    setup = "Run from the Go examples module." if language == "Go" else f"Save the script as {source}."
    return (
        f"<p>{REST_ENV} {setup} The interval and timeout are read together in seconds with a revision.</p>"
        f"<p><code>{escape(command)} /Common/tcp-check</code></p>"
        + example_block(language, (root / "wrapper/examples" / source).read_text(encoding="utf-8"),
                        anchor=f"managed-{language.lower()}")
    )


def virtual_example(root, language, *, tmsh=False):
    source, command = VIRTUAL_EXAMPLES[language]
    setup = "Run from the Go examples module." if language == "Go" else f"Save the script as {source}."
    if tmsh:
        command = f"{command} -tmsh /Common/frontend" if language == "Go" else f"{command} /Common/frontend --tmsh"
        detail = "The tmsh carrier uses the configured HTTPS connection."
    else:
        command += " /Common/frontend"
        detail = "An omitted requested field makes the REST read unavailable."
    return (
        f"<p>{REST_ENV} {setup} Read the listener, default pool and ordered iRules with one revision. {detail}</p>"
        f"<p><code>{escape(command)}</code></p>"
        + example_block(language, (root / "wrapper/examples" / source).read_text(encoding="utf-8"),
                        anchor=f"managed-{language.lower()}")
    )


def native_links(row):
    return sorted({ref["source"] for ref in row.get("vendor", [])})


def render_rest(root, page, language):
    metadata = json.loads(gzip.decompress((root / "docs/reference/rest-property-metadata.json.gz").read_bytes()))
    virtual = tomllib.loads((root / "docs/reference/ltm-virtual-fields.toml").read_text())
    groups = defaultdict(list)
    for row in rest_routes(root):
        path = row["path"]
        parts = path.split("/")
        group = parts[3] if len(parts) > 3 and parts[2] == "tm" else parts[2]
        route = f"routes/{identifier(path)}"
        groups[group].append(link(f"{route}/index.html", path))
        methods = route_methods(row)
        content = listing(link(f"{method.lower()}.html", method) for method in sorted(methods))
        if not methods:
            content = "<p>This route has no method pages.</p>"
        vendor = native_links(row)
        sources = listing(link(url, "Vendor endpoint reference") for url in vendor)
        property_sources = sorted({urldefrag(url).url for url in vendor} & metadata.keys())
        property_links = listing(link(url + "#properties", "Vendor property definitions") for url in property_sources)
        rows = [field for url in property_sources for field in metadata[url]]
        is_virtual = path in {usage.VIRTUAL, usage.VIRTUAL + "/{resource-id}"}
        property_link = ""
        if rows:
            property_link = '<p><a href="properties.html">Property reference</a></p>'
            definitions = "<p>The vendor table describes resource fields. Types, defaults and access can vary by BIG-IP build. For a collection GET, these describe its items.</p>"
            if is_virtual:
                definitions += "<h2>Common identity and readback properties</h2>" + usage.response_table(usage.ITEM_FIELDS)
            definitions += "<h2>Published properties</h2>" + usage.properties(rows, virtual["fields"] if is_virtual else {})
            page(f"rest/{route}/properties.html", f"Properties of {path}", definitions + property_links, "index.html")
        page(f"rest/{route}/index.html", path, content + property_link + sources, "../../index.html")
        for method in sorted(methods):
            body = f"<p>{METHODS.get(method, 'Native HTTP method.')}</p>"
            body += usage.examples(path, method, language, root=root)
            if method == "GET" and any(item["kind"] == "collection" for item in row.get("vendor", [])):
                body += "<h2>Collection response</h2><p>When present, the collection envelope uses these keys.</p>" + usage.response_table(usage.COLLECTION_FIELDS)
            managed_get = language in MANAGED_REFERENCE_LANGUAGES and method == "GET"
            if managed_get and path == TCP_MONITOR_ROUTE:
                body += "<h2>Managed monitor timing</h2>" + monitor_example(root, language)
            elif managed_get and path in {POOL_ROUTE, POOL_MEMBERS_ROUTE}:
                configuration = path == POOL_ROUTE
                other = POOL_MEMBERS_ROUTE if configuration else POOL_ROUTE
                body += "<h2>Managed pool example</h2>"
                body += pool_example(root, language, configuration=configuration)
                body += f"<p>{link(f'../{identifier(other)}/get.html', f'GET {other}')}</p>"
            elif managed_get and path == VIRTUAL_ROUTE:
                body += "<h2>Managed virtual-server configuration</h2>" + virtual_example(root, language)
            elif managed_get and path in REST_READS:
                kind, fields = REST_READS[path]
                projection = read_example(language, kind, fields, ssh=False, anchor=f"managed-{language.lower()}")
                body += ("<h2>Managed projection</h2><p>Use the typed adaptor to read the supported fields "
                         "without handling the native response envelope.</p>" + projection)
            body += property_link
            if is_virtual and method == "GET":
                body += "<h2>Common identity and readback properties</h2>" + usage.response_table(usage.ITEM_FIELDS)
                body += "<h2>Virtual server properties</h2>" + usage.properties(rows, virtual["fields"]) + property_links
            elif not rows:
                body += "<p>The collected vendor references do not provide a property table for this route.</p>"
            api = None
            if method in usage.READ_METHODS:
                if language == "Rust":
                    api = ("Rust API for ReadSession::inspect_endpoint",
                           "tcl_bigip_rest/managed/struct.ReadSession", "method.inspect_endpoint")
                elif language == "C":
                    api = ("C API for bigip_session_inspect_rest", "bigip_8h", "inspect_rest_c")
                elif language == "C++":
                    api = ("C++ API for ReadSession::inspect", "classbigip_1_1ReadSession", "inspect_rest_cpp")
                elif language == "Java":
                    api = ("Java API for ReadSession.inspect", "org/tcllsp/bigip/ReadSession",
                           "inspect(org.tcllsp.bigip.ReadSession.RestMethod,java.lang.String,java.util.List,java.util.Map)")
                elif language == "JavaScript":
                    api = (f"JavaScript API for Route.{method.lower()}", "Route", method.lower())
                elif language == "TypeScript":
                    api = (f"TypeScript API for Route.{method.lower()}", "classes/Route", method.lower())
                elif language == "Ruby":
                    api = (f"Ruby API for RestRoute#{method.lower()}", "BigIP/RestRoute", f"method-i-{method.lower()}")
                elif language == "Python":
                    api = (f"Python API for Route.{method.lower()}", "f5orchestrator.rest.Route", method.lower())
                elif language == "Tcl":
                    api = (f"TclOO API for RestRoute {method.lower()}", "RestRoute", method.lower())
                else:
                    api = (f"Go API for Route.{method.title()}", "Route", method.title())
            page(f"rest/{route}/{method.lower()}.html", f"{method} {path}", body + sources, "index.html", api)
    for group, routes in sorted(groups.items()):
        page(f"rest/{group}.html", f"iControl REST {group}", listing(routes), "index.html")
    body = (
        "<p>Open a route to find method examples, properties and vendor documentation. "
        "Live writes are disabled.</p>"
        + listing(link(f"{group}.html", f"{group} ({len(routes)} routes)") for group, routes in sorted(groups.items()))
    )
    page("rest/index.html", "iControl REST endpoint reference", body, "../catalogue.html")


TMSH_TOPOLOGY_PROGRAMS = {
    "Rust": (
        "rust/tcl-bigip-rest/examples/tmsh_topology.rs",
        ["cargo", "run", "--locked", "-p", "tcl-bigip-rest", "--features", "ssh", "--example", "tmsh_topology", "--"],
    ),
    "C": ("wrapper/examples/c_tmsh.c", ["./c_tmsh"]),
    "C++": ("wrapper/examples/cpp_tmsh.cpp", ["./cpp_tmsh"]),
    "Java": (
        "wrapper/examples/BigipTmsh.java",
        ["java", "--enable-native-access=ALL-UNNAMED", "-Djava.library.path=target/inspect-java/jni",
         "-cp", "target/inspect-java/classes", "wrapper/examples/BigipTmsh.java"],
    ),
    "JavaScript": ("wrapper/examples/javascript_tmsh.mjs", ["node", "wrapper/examples/javascript_tmsh.mjs"]),
    "TypeScript": ("wrapper/examples/typescript_tmsh.mts", ["npx", "tsx", "wrapper/examples/typescript_tmsh.mts"]),
    "Ruby": ("wrapper/examples/ruby_tmsh.rb", ["ruby", "-I", "wrapper/ruby/lib", "wrapper/examples/ruby_tmsh.rb"]),
}

TMSH_RUST_METHODS = {
    "virtual": "virtual_destination",
    "pool": "pool_members",
    "rule": "rule_source",
    "monitor": "monitor_interval",
}
TMSH_JS_METHODS = {
    "virtual": ("VirtualServer", "readConfiguration"),
    "pool": ("Pool", "members"),
    "rule": ("Rule", "source"),
    "monitor": ("Monitor", "interval"),
}
TMSH_RUBY_METHODS = {
    "virtual": ("ManagedVirtualServer", "read_configuration"),
    "pool": ("ManagedPool", "members"),
    "rule": ("ManagedRule", "source"),
    "monitor": ("ManagedMonitor", "interval"),
}


def tmsh_topology_example(root, language):
    source, runner = TMSH_TOPOLOGY_PROGRAMS[language]
    setup = usage.native_example_setup(language, source, runner[0])
    if language in {"Ruby", "JavaScript", "TypeScript"}:
        setup = (
            'make setup\ncargo build --locked --bin bigip-control-bridge\n'
            'export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"\n'
        )
    command = join([*runner, "/Common/checkout"])
    return (
        f"<h2>Read a linked topology</h2><p>{REST_ENV} Run from the repository root. "
        "Pass the qualified path of a virtual server to read it and follow its default pool, iRules, "
        "and TCP monitors. For SSH, set BIGIP_KNOWN_HOSTS to your OpenSSH known-hosts file. "
        "Set BIGIP_SSH_PORT or BIGIP_REST_PORT to override the corresponding port.</p>"
        "<p>The first invocation uses SSH. The second selects tmsh over HTTPS.</p>"
        f"<pre><code>{escape(setup + 'BIGIP_TMSH_TRANSPORT=ssh ' + command)}\n{escape('BIGIP_TMSH_TRANSPORT=rest ' + command)}</code></pre>"
        + example_block(language, (root / source).read_text(encoding="utf-8"), anchor=usage.reference_slug(language))
    )


def tmsh_topology_api(language, kind):
    if language == "Rust":
        method = TMSH_RUST_METHODS[kind]
        return (f"Rust API for LtmReader::{method}", "tcl_bigip_rest/managed/ltm/struct.LtmReader", f"method.{method}")
    if language == "C":
        return ("C API for bigip_session_read_object", "bigip_8h", "tmsh_read_c")
    if language == "C++":
        return ("C++ API for ReadSession::read", "classbigip_1_1ReadSession", "tmsh_read_cpp")
    if language == "Java":
        return ("Java API for ReadSession.observe", "org/tcllsp/bigip/ReadSession",
                "observe(org.tcllsp.bigip.Archive.Kind,java.lang.String,java.lang.String...)")
    if language == "Ruby":
        cls, member = TMSH_RUBY_METHODS[kind]
        return (f"Ruby API for {cls}#{member}", f"BigIP/{cls}", f"method-i-{member}")
    cls, member = TMSH_JS_METHODS[kind]
    if language == "TypeScript":
        return (f"TypeScript API for {cls}.{member}", f"classes/{cls}", member.lower())
    return (f"JavaScript API for {cls}.{member}", cls, member)


def render_tmsh(root, page, language):
    modules = defaultdict(list)
    for path, title in tmsh_topics(root):
        _, module, filename = path.split("/")
        modules[module].append(link(f"topics/{module}/{filename}", title))
        body = "<p>" + link(urljoin(TMSH, path), "F5 syntax, options and examples") + "</p>"
        api = None
        if title in TMSH_READS:
            kind, fields = TMSH_READS[title]
            body += (f"<h2>Managed list</h2><p>The adaptor uses <code>tmsh list {escape(title)}</code> "
                     "for one qualified object.</p>")
            if language in TMSH_TOPOLOGY_PROGRAMS:
                body += tmsh_topology_example(root, language)
                api = tmsh_topology_api(language, kind)
            else:
                body += read_example(language, kind, fields, ssh=True)
                if kind == "virtual":
                    body += "<h2>Read through tmsh over HTTPS</h2>" + virtual_example(root, language, tmsh=True)
                member, _ = PYTHON_OBJECTS[kind]
                if language == "Python":
                    api = (f"Python API for Adaptor.{member}", "f5orchestrator.adaptor.Adaptor", member)
                elif language == "Tcl":
                    api = (f"TclOO API for Adaptor {member}", "Adaptor", member)
                else:
                    method = "VirtualServer" if kind == "virtual" else kind.title()
                    api = (f"Go API for Adaptor.{method}", "Adaptor", method)
        else:
            body += "<p>Binding availability: reference only.</p>"
        page(f"tmsh/topics/{module}/{filename}", title, body, f"../../{module}.html", api)
    for module, topics in sorted(modules.items()):
        page(f"tmsh/{module}.html", f"tmsh {module}", listing(topics), "index.html")
    page(
        "tmsh/index.html", "tmsh command and topic reference",
        "<p>Browse the public F5 v17 command and topic inventory by module. "
        f"Each topic links to the vendor syntax and shows {language} calls where available.</p>"
        + listing(link(f"{module}.html", f"{module} ({len(topics)} topics)") for module, topics in sorted(modules.items())),
        "../catalogue.html",
    )


def render_objects(root, page, language):
    text = (root / "rust/tcl-bigip-rest/src/lifecycle.rs").read_text()
    variants = re.search(r"pub enum Kind \{([^}]+)\}", text).group(1).split(",")
    kinds = {re.sub(r"(?<!^)(?=[A-Z])", "_", variant.strip()).lower()
             for variant in variants if variant.strip()}
    if kinds != OBJECTS.keys():
        raise ValueError(f"Update managed object reference for {sorted(kinds ^ OBJECTS.keys())}")
    for kind, (name, authority, fields_description) in OBJECTS.items():
        authority_id = {"LTM": "east", "GTM": "dns", "AFM": "firewall", "Advanced WAF": "waf"}[authority]
        if kind == "pool":
            body = (
                f"<p>{escape(fields_description)}</p><p>Authority type: {authority}.</p>"
                "<h2>Read the pool configuration over iControl REST</h2>"
                + pool_example(root, language, configuration=True)
                + "<p>" + link(f"../rest/routes/{identifier(POOL_ROUTE)}/get.html", "REST pool resource")
                + " · " + link(f"../rest/routes/{identifier(POOL_MEMBERS_ROUTE)}/get.html", "REST pool members")
                + "</p>"
            )
        elif language == "Python":
            if kind == "virtual":
                program = (root / "wrapper/examples/python_observe.py").read_text()
                inputs = (
                    "Pass the virtual path as the first argument. For a live read, set BIGIP_HOST, "
                    "BIGIP_USERNAME and BIGIP_PASSWORD. To use a snapshot, pass --scf and its filename."
                )
            elif kind in PYTHON_OBJECTS:
                _, properties = PYTHON_OBJECTS[kind]
                fields = " ".join(properties)
                program = python_read_program(kind, fields, ssh=False)
                inputs = REST_ENV
            else:
                lookup = {
                    "wide_ip": "obj = appliance.wide_ip(sys.argv[2])\n"
                               "print(obj.path, obj.record_type)\n"
                               "for pool in obj.pools:\n    print(pool.path, pool.record_type)",
                    "dns_pool": "obj = appliance.dns_pool(sys.argv[2])\n"
                                "print(obj.path, obj.record_type, obj.member_names)",
                }.get(kind,
                    f"obj = appliance.reference(adaptor.ObjectKind.{kind.upper()}, sys.argv[2])\n"
                    "print(obj.path, obj.id.kind.value)")
                program = (
                    "import sys\nfrom f5orchestrator import adaptor, drivers\n\n"
                    "appliance = adaptor.Adaptor(driver=drivers.SCF(sys.argv[1]))\n"
                    + lookup
                )
                inputs = "Pass the SCF path and the fully qualified object path as arguments."
            title = "Read a managed object" if kind in {*PYTHON_OBJECTS, "dns_pool", "wide_ip"} else "Create a managed reference"
            body = (
                f"<p>{escape(fields_description)}</p><p>Authority type: {authority}.</p>"
                f"<h2>{title}</h2><p>{escape(inputs)}</p>"
                + example_block(language, program)
            )
        elif language == "Tcl":
            method = "virtual_server" if kind == "virtual" else kind
            available = {
                "virtual": "destination pool",
                "rule": "source", "monitor": "interval timeout", "dns_pool": "record_type member_names",
                "wide_ip": "record_type",
            }.get(kind, "")
            reads = ("\n" + tcl_read_properties(available)) if available else ""
            if kind == "wide_ip":
                reads += "\nputs [lmap pool [$obj pools] {$pool path}]"
            program = (
                "package require bigip::binding 2.0\n"
                "if {$argc != 2} {error {usage: tclsh object.tcl SNAPSHOT.scf OBJECT_PATH}}\n"
                "lassign $argv snapshot path\n"
                "set driver [::bigip::SCF new $snapshot]\n"
                f"set adaptor [::bigip::Adaptor new $driver -authority {authority_id}]\n"
                "try {\n"
                + indent(f"set obj [$adaptor {method} $path]\nputs [[$obj partition] name]{reads}", "    ")
                + "\n} finally {\n    $adaptor destroy\n    $driver destroy\n}\n"
            )
            body = (
                f"<p>{escape(fields_description)}</p><p>Authority type: {authority}.</p>"
                "<h2>TclOO object</h2><p>Pass an SCF and the fully qualified object path.</p>"
                + example_block(language, program)
            )
        else:
            method, available = {
                "virtual": ("VirtualServer", "destination pool"),
                "rule": ("Rule", "source"),
                "monitor": ("Monitor", "interval timeout"),
                "dns_pool": ("DNSPool", "record_type member_names"),
                "wide_ip": ("WideIP", "record_type pools"),
            }.get(kind, ("Reference", ""))
            arguments = "os.Args[2]" if available else f'{json.dumps(kind)}, os.Args[2]'
            program = go_program(
                'if len(os.Args) != 3 {\n\tlog.Fatal("usage: object SNAPSHOT.scf OBJECT_PATH")\n}\n'
                f'appliance := (bigip.Client{{}}).Adaptor("{authority_id}", bigip.Archive(os.Args[1], bigip.SCF))\n'
                f'obj, err := appliance.{method}({arguments})\n'
                'if err != nil {\n\tlog.Fatal(err)\n}\n'
                'result := map[string]any{"object": obj.ID()}'
                + ("\nctx := context.Background()\n" + go_managed_reads(available) if available else ""),
                packages=("context",) if available else (),
            )
            body = (
                f"<p>{escape(fields_description)}</p><p>Authority type: {authority}.</p>"
                "<h2>Go object</h2><p>Pass an SCF and the fully qualified object path.</p>"
                + example_block(language, program)
            )

        if kind == "virtual":
            body += "<h2>Read the configuration over iControl REST</h2>" + virtual_example(root, language)
            body += "<p>" + link(f"../rest/routes/{identifier(VIRTUAL_ROUTE)}/get.html", "REST virtual-server resource") + "</p>"

        api = None
        if language == "Python":
            managed_class = {
                "monitor": "ManagedMonitor", "pool": "ManagedPool", "rule": "ManagedRule",
                "virtual": "ManagedVirtualServer", "dns_pool": "ManagedDnsPool", "wide_ip": "ManagedWideIp",
            }.get(kind, "ManagedObject")
            api = (f"Python API for {managed_class}", f"f5orchestrator.adaptor.{managed_class}", None)
        elif language == "Tcl":
            cls = {"virtual": "VirtualServer", "wide_ip": "WideIp", "dns_pool": "DnsPool",
                   "dns_server_virtual": "DnsServerVirtual", "waf_policy": "WafPolicy",
                   "firewall_policy": "FirewallPolicy"}.get(kind, kind.title())
            api = (f"TclOO API for {cls}", cls, None)
        else:
            cls = {"virtual": "VirtualServer", "wide_ip": "WideIP", "dns_pool": "DNSPool",
                   "pool": "Pool", "rule": "Rule", "monitor": "Monitor"}.get(kind, "ManagedObject")
            api = (f"Go API for {cls}", cls, None)
        page(f"objects/{kind.replace('_', '-')}.html", name, body, "index.html", api)
    page(
        "objects/index.html", "Managed BIG-IP objects",
        listing(link(f"{kind.replace('_', '-')}.html", row[0]) for kind, row in OBJECTS.items()),
        "../catalogue.html",
    )


def render(root, language, write):
    count = 0

    def page(path, title, body, parent, api=None):
        nonlocal count
        write(path, title, f'<p>{link(parent, "Reference index")}</p><h1>{escape(title)}</h1>{body}', api)
        count += 1

    sections = [
        ("rest/index.html", "iControl REST routes and their methods"),
        ("tmsh/index.html", "tmsh commands and topics"),
        ("archive/index.html", "Read-only archive drivers"),
    ]
    if language in MANAGED_REFERENCE_LANGUAGES:
        sections.append(("objects/index.html", "Managed BIG-IP objects"))
    page(
        "catalogue.html", f"BIG-IP {language} management reference",
        listing(link(path, label) for path, label in sections),
        {"JavaScript": "../../js/README.html", "TypeScript": "../../js/typescript.html"}
        .get(language, f"../{usage.reference_slug(language)}.html"),
    )
    render_rest(root, page, language)
    render_tmsh(root, page, language)
    archive.render(root, language, page)
    if language in MANAGED_REFERENCE_LANGUAGES:
        render_objects(root, page, language)
    return count
