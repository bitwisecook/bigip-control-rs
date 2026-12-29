# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render the reference pages of all languages from the REST route and tmsh topic inventories."""

from collections import Counter, defaultdict
import gzip
from hashlib import sha256
from html import escape
import json
import re
from shlex import join
import tomllib
from urllib.parse import urldefrag, urljoin

import render_archive_reference as archive
import render_rest_usage as usage
from manual_examples import REST_ENV, example_block, example_source, python_example

from binding_catalogue import TMSH, TMSH_READS, rest_routes, route_methods, tmsh_topics

MANAGED_REFERENCE_LANGUAGES = ("Tcl", "Go", "Python")
REST_REFERENCE_LANGUAGES = tuple(dict.fromkeys((*MANAGED_REFERENCE_LANGUAGES, *usage.INSPECTION_PROGRAMS)))

TCP_MONITOR_ROUTE = "/mgmt/tm/ltm/monitor/tcp/{resource-id}"
MONITOR_EXAMPLES = {
    "Go": ("adaptor/monitor-timing/main.go", "go run ./adaptor/monitor-timing"),
    "Python": ("adaptor/monitor_timing.py", "python adaptor/monitor_timing.py"),
    "Tcl": ("adaptor/monitor_timing.tcl", "tclsh adaptor/monitor_timing.tcl"),
}
POOL_ROUTE = "/mgmt/tm/ltm/pool/{resource-id}"
POOL_MEMBERS_ROUTE = f"{POOL_ROUTE}/members"
POOL_EXAMPLES = {
    "Go": ("adaptor/pool-members/main.go", "go run ./adaptor/pool-members"),
    "Python": ("adaptor/pool_members.py", "python adaptor/pool_members.py"),
    "Tcl": ("adaptor/pool_members.tcl", "tclsh adaptor/pool_members.tcl"),
}

VIRTUAL_ROUTE = "/mgmt/tm/ltm/virtual/{resource-id}"
VIRTUAL_EXAMPLES = {
    "Go": ("adaptor/virtual-configuration/main.go", "go run ./adaptor/virtual-configuration"),
    "Python": ("adaptor/virtual_configuration.py", "python adaptor/virtual_configuration.py"),
    "Tcl": ("adaptor/virtual_configuration.tcl", "tclsh adaptor/virtual_configuration.tcl"),
}

REST_READS = {
    "/mgmt/tm/ltm/rule/{resource-id}": "rule",
}
METHODS = {
    "GET": "Reads the resource or the collection.",
    "HEAD": "Read response headers.",
    "OPTIONS": "Reads the list of methods that the endpoint accepts.",
    "POST": "Creates a resource, or does an action of this route.",
    "PUT": "Replaces the resource. The request contains all the fields of the endpoint.",
    "PATCH": "Changes fields of a resource that exists.",
    "DELETE": "Deletes the resource, if the endpoint permits it.",
}
OBJECTS = {
    "monitor": ("Monitor", "LTM"),
    "pool": ("Pool", "LTM"),
    "rule": ("iRule", "LTM"),
    "virtual": ("Virtual server", "LTM"),
    "profile": ("Profile", "LTM"),
    "firewall_policy": ("Firewall policy", "AFM"),
    "waf_policy": ("WAF policy", "Advanced WAF"),
    "dns_server_virtual": ("DNS server virtual", "GTM"),
    "dns_pool": ("DNS pool", "GTM"),
    "wide_ip": ("Wide IP", "GTM"),
}


SETUP = {
    "Python": usage.PYTHON_MANUAL_SETUP + " Change to bindings/python/examples.",
    "Go": "Run it from bindings/go/examples. The package connect in that folder opens the connection.",
    "Tcl": "Run it from bindings/tcl/examples. The script connect.tcl in that folder opens the connection.",
}


def link(href, title):
    return f'<a href="{escape(href, quote=True)}">{escape(title)}</a>'


def listing(entries):
    return "<ul>" + "".join(f"<li>{entry}</li>" for entry in entries) + "</ul>"


def identifier(value):
    name = re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-")[:75]
    return f"{name}-{sha256(value.encode()).hexdigest()[:10]}"



# The component of each kind of object for the object program, and what the page says about it.
COMPONENTS = {
    "monitor": ("ltm/monitor/tcp", "The interval, the timeout and the other fields of a TCP monitor."),
    "pool": ("ltm/pool", "The members and the monitor policy. The REST, tmsh and archive drivers can read them."),
    "rule": ("ltm/rule", "The Tcl source of the iRule."),
    "virtual": ("ltm/virtual", "The destination, the default pool, the attached iRules and the other fields."),
    "profile": ("ltm/profile/tcp", "The fields of a profile. The component names its type, such as ltm/profile/tcp."),
    "firewall_policy": ("security/firewall/policy", "The rules and the other fields of a firewall policy."),
    "waf_policy": ("asm/policy", "The fields of a WAF policy."),
    "dns_server_virtual": ("gtm/server", "A virtual server of a DNS server is a part of the gtm/server object. "
                           "It links a DNS pool member to an LTM listener."),
    "dns_pool": ("gtm/pool/a", "The members and the other fields of a DNS pool. The component gives the record type."),
    "wide_ip": ("gtm/wideip/a", "The pools and the other fields of a wide IP. The component gives the record type."),
}


# A program that reads an object of any kind: its source, the folder to run it from and its command.
OBJECT_PROGRAMS = {
    "Go": ("adaptor/object/main.go", "bindings/go/examples", "go run ./adaptor/object -from"),
    "Python": ("adaptor/object.py", "bindings/python/examples", "python adaptor/object.py"),
    "Tcl": ("adaptor/object.tcl", "bindings/tcl/examples", "tclsh adaptor/object.tcl"),
}


PYTHON_FIXTURE_OBJECTS = {
    "monitor": "/Tenant/App/check",
    "pool": "/Tenant/App/backend",
    "rule": "/Tenant/App/policy",
    "virtual": "/Tenant/App/checkout",
    "dns_pool": "/Tenant/App/dns",
    "wide_ip": "/Tenant/App/checkout.example.test",
}


def object_example(root, language, kind, sources, *, name="/Common/example", anchor=None):
    component, _ = COMPONENTS[kind]
    program, folder, runner = OBJECT_PROGRAMS[language]
    setup = usage.native_example_setup(language, "", "") + f"cd {folder}\n"
    commands = "\n".join(f"{runner} {source} {component} {name}" for source in sources)
    if language == "Python":
        snippet = (
            f"key = device.key({component!r}, {name!r})\n"
            "found = device.load(keys=[key]).get(key)\n"
            "if found is not None and found.observation is not None:\n"
            "    print(found.observation.fields)\n"
        )
        return (
            f"<p>{usage.PYTHON_MANUAL_SETUP} The excerpt uses a configured <code>Device</code>.</p>"
            f"<pre><code>{escape(setup + commands)}</code></pre>"
            "<p>The full program prints the object's name and the fields supplied by the source.</p>"
            + python_example(program, snippet, anchor=anchor)
        )
    return (
        "<p>Run it from the repository root. The arguments are the component and the full path of the object. "
        "The program prints the fields that the source has.</p>"
        f"<pre><code>{escape(setup + commands)}</code></pre>"
        + example_block(language, example_source(root, language, program), anchor=anchor)
    )


def read_example(root, language, kind, *, ssh, anchor=None):
    inputs = REST_ENV
    if ssh:
        inputs += " Set BIGIP_KNOWN_HOSTS to the path of your OpenSSH known-hosts file."
    sources = ("ssh", "shell") if ssh else ("rest",)
    return f"<p>{inputs}</p>" + object_example(root, language, kind, sources, anchor=anchor)


def pool_example(root, language, *, configuration):
    source, command = POOL_EXAMPLES[language]
    arguments = " /Common/backend" + (" --with-monitor" if configuration else "")
    setup = SETUP[language]
    details = (
        "The adaptor reads the generation and the monitor policy of the pool before and after the member pages."
        if configuration else
        "The adaptor reads all the member pages, and keeps the names of members that are not resolved."
    )
    if language == "Python":
        output = "print(pool.monitor.mode if pool.monitor else 'default')" if configuration else "print(list(pool.members))"
        snippet = (
            "from bigip_control.model import ltm\n\n"
            "pool = device.load(ltm.Pool, '/Common/backend').get(ltm.Pool, '/Common/backend')\n"
            "if pool is not None and pool.field_state('members').state == 'known':\n"
            f"    {output}\n"
        )
        return (
            f"<p>{REST_ENV} {setup} {details}</p><p>The excerpt uses a configured <code>Device</code>.</p>"
            f"<p><code>{escape(command + arguments)}</code></p>"
            + python_example(source, snippet, anchor="managed-python")
        )
    return (
        f"<p>{REST_ENV} {setup} {details}</p>"
        f"<p><code>{escape(command + arguments)}</code></p>"
        + example_block(language, example_source(root, language, source),
                        anchor=f"managed-{language.lower()}")
    )


def monitor_example(root, language):
    source, command = MONITOR_EXAMPLES[language]
    setup = SETUP[language]
    if language == "Python":
        snippet = (
            "from bigip_control.model import ltm\n\n"
            "path = '/Common/tcp-check'\n"
            "monitor = device.load(ltm.MonitorTcp, path).get(ltm.MonitorTcp, path)\n"
            "if monitor is not None:\n"
            "    print(monitor.interval, monitor.timeout)\n"
        )
        return (
            f"<p>{REST_ENV} {setup} The excerpt uses a configured <code>Device</code>.</p>"
            "<p>The full program prints the interval and timeout in seconds. It gives the revision for both values.</p>"
            f"<p><code>{escape(command)} /Common/tcp-check</code></p>"
            + python_example(source, snippet, anchor="managed-python")
        )
    return (
        f"<p>{REST_ENV} {setup} The program reads the interval and the timeout together, in seconds, with one revision.</p>"
        f"<p><code>{escape(command)} /Common/tcp-check</code></p>"
        + example_block(language, example_source(root, language, source),
                        anchor=f"managed-{language.lower()}")
    )


def virtual_example(root, language, *, tmsh=False):
    source, command = VIRTUAL_EXAMPLES[language]
    setup = SETUP[language]
    if tmsh:
        command = f"{command} -tmsh /Common/frontend" if language == "Go" else f"{command} /Common/frontend --tmsh"
        detail = "The tmsh commands use the configured HTTPS connection."
    else:
        command += " /Common/frontend"
        detail = "If the response does not contain a requested field, the result is unavailable."
    if language == "Python":
        snippet = (
            "from bigip_control.model import ltm\n\n"
            "path = '/Common/frontend'\n"
            "listener = device.load(ltm.Virtual, path).get(ltm.Virtual, path)\n"
            "if listener is not None:\n"
            "    print(listener.destination, listener.links.default_pool.name, listener.rules.names)\n"
        )
        return (
            f"<p>{REST_ENV} {setup} {detail}</p><p>The excerpt uses a configured <code>Device</code>.</p>"
            "<p>The full program prints the destination, the default pool and the iRules in order.</p>"
            f"<p><code>{escape(command)}</code></p>"
            + python_example(source, snippet, anchor="managed-python")
        )
    return (
        f"<p>{REST_ENV} {setup} The program reads the listener, the default pool and the ordered iRules with one revision. {detail}</p>"
        f"<p><code>{escape(command)}</code></p>"
        + example_block(language, example_source(root, language, source),
                        anchor=f"managed-{language.lower()}")
    )


def native_links(row):
    return sorted({ref["source"] for ref in row.get("vendor", [])})


def render_rest(root, page, language):
    metadata = json.loads(gzip.decompress((root / "catalogue/rest-property-metadata.json.gz").read_bytes()))
    virtual = tomllib.loads((root / "catalogue/ltm-virtual-fields.toml").read_text())
    groups = defaultdict(list)
    for row in rest_routes(root):
        path = row["path"]
        parts = path.split("/")
        group = parts[3] if len(parts) > 3 and parts[2] == "tm" else parts[2]
        route = f"routes/{identifier(path)}"
        groups[group].append(link(f"{route}/index.html", path))
        methods = route_methods(row)
        python_read = next((method.lower() for method in ("GET", "HEAD", "OPTIONS") if method in methods), None)
        example_link = ""
        if language == "Python" and python_read:
            example_link = f'<p>{link(f"{python_read}.html#python", f"Python {python_read.upper()} example")}</p>'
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
            definitions = "<p>The vendor table gives the fields of the resource. The types, the defaults and the access can be different in each BIG-IP build. The table can show <code>read/write</code> for a field that only the system sets, for example a status or a time. For a GET of a collection, the fields are those of its items.</p>"
            if is_virtual:
                definitions += "<h2>Common identity and readback properties</h2>" + usage.response_table(usage.ITEM_FIELDS)
            definitions += "<h2>Published properties</h2>" + usage.properties(rows, virtual["fields"] if is_virtual else {})
            page(f"rest/{route}/properties.html", f"Properties of {path}",
                 definitions + property_links + example_link, "index.html")
        page(f"rest/{route}/index.html", path, content + property_link + example_link + sources, "../../index.html")
        for method in sorted(methods):
            body = f"<p>{METHODS.get(method, 'Native HTTP method.')}</p>"
            if language == "Python":
                if method in usage.READ_METHODS:
                    body += usage.python_route_definition(root, method)
                body += "<!-- catalogue-system-context -->"
            body += usage.examples(path, method, language, root=root)
            if method not in usage.READ_METHODS:
                body += example_link
            if method == "GET" and any(item["kind"] == "collection" for item in row.get("vendor", [])):
                body += "<h2>Collection response</h2><p>If the response has a collection envelope, the envelope has these keys.</p>" + usage.response_table(usage.COLLECTION_FIELDS)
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
                kind = REST_READS[path]
                projection = read_example(root, language, kind, ssh=False, anchor=f"managed-{language.lower()}")
                body += ("<h2>Managed projection</h2><p>The typed adaptor reads the supported fields. "
                         "Your program does not receive the native response envelope.</p>" + projection)
            body += property_link
            if is_virtual and method == "GET":
                body += "<h2>Common identity and readback properties</h2>" + usage.response_table(usage.ITEM_FIELDS)
                body += "<h2>Virtual server properties</h2>" + usage.properties(rows, virtual["fields"]) + property_links
            elif not rows:
                body += "<p>The vendor references do not have a property table for this route.</p>"
            api = None
            if method in usage.READ_METHODS:
                if language == "Rust":
                    api = ("Rust API for RestDriver::inspect_endpoint",
                           "bigip_control/driver/rest/struct.RestDriver", "method.inspect_endpoint")
                elif language == "C":
                    api = ("C API for bigip_driver_inspect_rest", "driver_8h", "driver_inspect_rest_c")
                elif language == "C++":
                    api = ("C++ API for Driver::inspect", "classbigip_1_1Driver", "inspect_rest_cpp")
                elif language == "Java":
                    api = ("Java API for RestDriver.inspect", "io/github/bitwisecook/bigip/driver/RestDriver",
                           "inspect(io.github.bitwisecook.bigip.driver.RestMethod,java.lang.String,java.util.List,java.util.Map)")
                elif language == "JavaScript":
                    api = (f"JavaScript API for Route.{method.lower()}", "classes/Route", method.lower())
                elif language == "TypeScript":
                    api = (f"TypeScript API for Route.{method.lower()}", "classes/Route", method.lower())
                elif language == "Ruby":
                    api = (f"Ruby API for RestRoute#{method.lower()}", "BigIP/RestRoute", f"method-i-{method.lower()}")
                elif language == "Python":
                    api = (f"Python API for Route.{method.lower()}", "bigip_control.driver.rest.Route", method.lower())
                elif language == "Tcl":
                    api = (f"TclOO API for RestRoute {method.lower()}", "RestRoute", method.lower())
                else:
                    api = ("Go API for RestDriver.Inspect", "adaptor/native/RestDriver", "Inspect")
            page(f"rest/{route}/{method.lower()}.html", f"{method} {path}", body + sources, "index.html", api)
    for group, routes in sorted(groups.items()):
        page(f"rest/{group}.html", f"iControl REST {group}", listing(routes), "index.html")
    body = (
        "<p>Open a route to see the examples for each method, the properties and the vendor documentation. "
        + ("The Python route interface sends read-only requests.</p>" if language == "Python" else
           "The library does not send writes to a device.</p>")
        + listing(link(f"{group}.html", f"{group} ({len(routes)} routes)") for group, routes in sorted(groups.items()))
    )
    page("rest/index.html", "iControl REST endpoint reference", body, "../catalogue.html")


TMSH_TOPOLOGY_PROGRAMS = {
    "Rust": (
        "crates/control/examples/tmsh_topology.rs",
        ["cargo", "run", "--locked", "-p", "bigip-control", "--features", "ssh", "--example", "tmsh_topology", "--"],
    ),
    "C": ("bindings/c/examples/adaptor/tmsh.c", ["./c_tmsh"]),
    "C++": ("bindings/cpp/examples/adaptor/tmsh.cpp", ["./cpp_tmsh"]),
    "Java": (
        "bindings/java/examples/driver/BigipTmsh.java",
        ["java", "--enable-native-access=ALL-UNNAMED", "-Djava.library.path=target/inspect-java/jni",
         "-cp", "target/inspect-java/classes", "bindings/java/examples/driver/BigipTmsh.java"],
    ),
    "JavaScript": ("bindings/js/examples/driver/tmsh.mjs", ["node", "bindings/js/examples/driver/tmsh.mjs"]),
    "TypeScript": ("bindings/js/examples/driver/tmsh.mts", ["node", "bindings/js/examples/driver/tmsh.mts"]),
    "Ruby": ("bindings/ruby/examples/driver/tmsh.rb", ["ruby", "-I", "bindings/ruby/lib", "bindings/ruby/examples/driver/tmsh.rb"]),
}


def tmsh_topology_example(root, language):
    source, runner = TMSH_TOPOLOGY_PROGRAMS[language]
    setup = usage.native_example_setup(language, source, runner[0])
    command = join([*runner, "/Common/checkout"])
    return (
        f"<h2>Read a linked topology</h2><p>{REST_ENV} Run it from the repository root. "
        "The argument is the full path of a virtual server. The program reads it, and follows the links to its "
        "default pool, iRules and TCP monitors. For SSH, set BIGIP_KNOWN_HOSTS to the path of your OpenSSH "
        "known-hosts file. To change a port, set BIGIP_SSH_PORT or BIGIP_REST_PORT.</p>"
        "<p>The first command uses SSH. The second command uses tmsh over HTTPS.</p>"
        f"<pre><code>{escape(setup + 'BIGIP_TMSH_TRANSPORT=ssh ' + command)}\n{escape('BIGIP_TMSH_TRANSPORT=rest ' + command)}</code></pre>"
        + example_block(language, (root / source).read_text(encoding="utf-8"), anchor=usage.reference_slug(language))
    )


LOAD_API = {
    "Go": ("Go API for Device.Load", "adaptor/native/Device", "Load"),
    "Python": ("Python API for Device.load", "bigip_control.Device", "load"),
    "Tcl": ("TclOO API for Device load", "Device", "load"),
}


def tmsh_topology_api(language):
    if language == "Rust":
        return ("Rust API for tmsh Query::run", "bigip_control/driver/tmsh/query/struct.Query", "method.run")
    if language == "C":
        return ("C API for bigip_device_load", "control_8h", "device_load_c")
    if language == "C++":
        return ("C++ API for Device::load", "classbigip_1_1Device", "device_load_cpp")
    if language == "Java":
        return ("Java API for Device.load", "io/github/bitwisecook/bigip/adaptor/Device",
                "load(io.github.bitwisecook.bigip.adaptor.LoadOptions)")
    if language == "Ruby":
        return ("Ruby API for Device#load", "BigIP/Device", "method-i-load")
    if language == "TypeScript":
        return ("TypeScript API for Device.load", "classes/Device", "load")
    return ("JavaScript API for Device.load", "classes/Device", "load")


def tmsh_topic_path(vendor_path):
    return "tmsh/topics/" + vendor_path.split("/", 1)[1]


def python_tmsh_aliases(root):
    """Preserve distinct vendor topics on case-insensitive filesystems."""
    topics = [tmsh_topic_path(path) for path, _ in tmsh_topics(root)]
    case_count = Counter(path.casefold() for path in topics)
    aliases = {}
    for path in topics:
        folded = path.casefold()
        if path != folded and case_count[folded] > 1:
            stem, suffix = folded.rsplit(".", 1)
            disambiguator = sha256(path.encode()).hexdigest()[:10]
            aliases[path] = f"{stem}-{disambiguator}.{suffix}"
    return aliases


def render_tmsh(root, page, language):
    modules = defaultdict(list)
    aliases = python_tmsh_aliases(root) if language == "Python" else {}
    for path, title in tmsh_topics(root):
        _, module, _ = path.split("/")
        topic = tmsh_topic_path(path)
        location = aliases.get(topic, topic)
        modules[module].append(link(location.removeprefix("tmsh/"), title))
        body = "<p>" + link(urljoin(TMSH, path), "F5 syntax, options and examples") + "</p>"
        api = None
        if title in TMSH_READS:
            kind = TMSH_READS[title]
            body += (f"<h2>Managed list</h2><p>The adaptor runs <code>tmsh list {escape(title)}</code> "
                     "for one object, and you give its full path.</p>")
            if language in TMSH_TOPOLOGY_PROGRAMS:
                body += tmsh_topology_example(root, language)
                api = tmsh_topology_api(language)
            else:
                body += read_example(root, language, kind, ssh=True)
                if kind == "virtual":
                    body += "<h2>Read through tmsh over HTTPS</h2>" + virtual_example(root, language, tmsh=True)
                api = LOAD_API[language]
        else:
            if language == "Python":
                body += ("<h2>Binding availability</h2><p>This topic describes vendor syntax. "
                         "The Python managed adaptor does not expose a dedicated operation for it.</p>")
            else:
                body += "<p>Binding availability: reference only.</p>"
        page(location, title, body, f"../../{module}.html", api)
    for module, topics in sorted(modules.items()):
        page(f"tmsh/{module}.html", f"tmsh {module}", listing(topics), "index.html")
    page(
        "tmsh/index.html", "tmsh command and topic reference",
        "<p>These are the public F5 v17 commands and topics, for each module. "
        f"Each topic has a link to the vendor syntax. If {language} can call it, the topic has an example.</p>"
        + listing(link(f"{module}.html", f"{module} ({len(topics)} topics)") for module, topics in sorted(modules.items())),
        "../catalogue.html",
    )


def render_objects(root, page, language):
    projection = (root / "crates/adaptor/src/projection.rs").read_text()
    managed = re.search(r"^const MANAGED: .*? = \[\n(.*?)^\];", projection, re.M | re.S)
    if managed is None:
        raise ValueError("Cannot find managed projection families")
    families = re.findall(r'\(\s*"([^"]+)",', managed[1])
    aliases = {"gtm pool *": "dns_pool", "gtm wideip *": "wide_ip"}
    kinds = {aliases.get(family, family.removeprefix("ltm ").removesuffix(" *")) for family in families}
    reference_only = {"profile", "firewall_policy", "waf_policy", "dns_server_virtual"}
    documented = OBJECTS.keys() - reference_only
    if kinds != documented:
        raise ValueError(f"Update managed object reference for {sorted(kinds ^ documented)}")
    for kind, (name, authority) in OBJECTS.items():
        component, description = COMPONENTS[kind]
        if kind == "pool":
            body = (
                f"<p>{escape(description)}</p><p>Authority type: {authority}.</p>"
                "<h2>Read the pool configuration over iControl REST</h2>"
                + pool_example(root, language, configuration=True)
                + "<p>" + link(f"../rest/routes/{identifier(POOL_ROUTE)}/get.html", "REST pool resource")
                + " · " + link(f"../rest/routes/{identifier(POOL_MEMBERS_ROUTE)}/get.html", "REST pool members")
                + "</p>"
            )
        else:
            fixture_name = PYTHON_FIXTURE_OBJECTS.get(kind) if language == "Python" else None
            if fixture_name:
                example = object_example(root, language, kind, ("../../../fixtures/archive-objects.scf",),
                                         name=fixture_name)
            else:
                example = object_example(root, language, kind, ("/path/to/snapshot.scf",))
            body = (
                f"<p>{escape(description)}</p><p>Authority type: {authority}. Component: <code>{component}</code>.</p>"
                "<h2>Read the object from a snapshot</h2>" + example
            )

        if language == "Python" and kind == "pool":
            body += "<h2>Read the bundled pool snapshot</h2>"
            body += object_example(root, language, kind, ("../../../fixtures/archive-objects.scf",),
                                   name=PYTHON_FIXTURE_OBJECTS[kind])

        if language == "Python" and kind in reference_only:
            body += ("<h2>Binding availability</h2><p>This topic identifies a catalogue kind or component. "
                     "The snapshot example uses the generic object read and prints only the fields it can establish.</p>")

        if kind == "virtual":
            body += "<h2>Read the configuration over iControl REST</h2>" + virtual_example(root, language)
            body += "<p>" + link(f"../rest/routes/{identifier(VIRTUAL_ROUTE)}/get.html", "REST virtual-server resource") + "</p>"

        page(f"objects/{kind.replace('_', '-')}.html", name, body, "index.html", LOAD_API[language])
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
        "../../" + {
            "JavaScript": "bindings/js/README.html", "TypeScript": "bindings/js/typescript.html",
            "Rust": "crates/control/docs/index.html",
        }.get(language, f"bindings/{usage.reference_slug(language)}/docs/index.html"),
    )
    render_rest(root, page, language)
    render_tmsh(root, page, language)
    archive.render(root, language, page)
    if language in MANAGED_REFERENCE_LANGUAGES:
        render_objects(root, page, language)
    return count
