# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Render Tcl reference pages from the public endpoint and topic inventories."""

from collections import defaultdict
from hashlib import sha256
from html import escape
import json
from pathlib import Path
import re
from urllib.parse import urljoin

TMSH = "https://clouddocs.f5.com/cli/tmsh-reference/latest/"
TMSH_READS = {
    "ltm monitor tcp": ("monitor", "interval timeout"),
    "ltm pool": ("pool", "members monitor_policy"),
    "ltm rule": ("rule", "source"),
    "ltm virtual": ("virtual", "destination pool rule_paths"),
}
REST_READS = {
    "/mgmt/tm/ltm/monitor/tcp/{resource-id}": ("monitor", "interval timeout"),
    "/mgmt/tm/ltm/pool/{resource-id}": ("pool", "monitor_policy"),
    "/mgmt/tm/ltm/rule/{resource-id}": ("rule", "source"),
    "/mgmt/tm/ltm/virtual/{resource-id}": ("virtual", "destination pool rule_paths"),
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
    "pool": ("Pool", "LTM", "Backend members and monitor policy. REST exposes the monitor policy; configuration and tmsh expose supported member lists."),
    "rule": ("iRule", "LTM", "Source text exposed as the managed source field."),
    "virtual": ("Virtual server", "LTM", "Destination, default pool and configured iRule attachments."),
    "profile": ("Profile", "LTM", "Estate identity. A managed Tcl profile observation is unavailable."),
    "firewall_policy": ("Firewall policy", "AFM", "Borrowed estate dependency. A managed Tcl firewall observation is unavailable."),
    "waf_policy": ("WAF policy", "Advanced WAF", "Borrowed estate dependency. A managed Tcl WAF observation is unavailable."),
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


def read_example(kind, fields):
    return (
        'set driver [dict create kind ssh host bigip.example.net username reader \\\n'
        '    password $password known_hosts ~/.ssh/known_hosts]\n'
        f'set id [dict create authority east partition Common kind {kind} name /Common/example]\n'
        f'::bigip::observe [dict create driver $driver id $id fields {{{fields}}}]'
    )


def native_links(row):
    return sorted({ref["source"] for ref in row.get("vendor", [])})


def method_rows(row):
    result = defaultdict(list)
    for profile, capture in row.get("captures", {}).items():
        for method in set(capture["exercised"]) | set(capture["allow"]):
            observed = method in capture["exercised"]
            result[method].append(
                f"{profile}: {'exercised' if observed else 'advertised'}"
            )
    for item in row.get("templates", []):
        for method in set(item["documented"]) | set(item["advertised"]) | set(item["exercised"]):
            status = "exercised" if method in item["exercised"] else (
                "advertised" if method in item["advertised"] else "documented"
            )
            result[method].append(f'{item["source"]}: {status}')
    for item in row.get("vendor", []):
        for method in item["methods"]:
            result[method].append("Vendor reference: documented")
    if row.get("captures"):
        result["OPTIONS"].extend(
            f"{profile}: OPTIONS returned {capture['options_status']}"
            for profile, capture in row["captures"].items()
            if capture["options_status"] is not None
        )
    return result


def render_rest(root, page):
    catalogue = json.loads((root / "rust/tcl-bigip-rest/data/v21-routes.json").read_text())
    groups = defaultdict(list)
    for row in catalogue["routes"]:
        path = row["path"]
        parts = path.split("/")
        group = parts[3] if len(parts) > 3 and parts[2] == "tm" else parts[2]
        route = f"routes/{identifier(path)}"
        groups[group].append(link(f"{route}/index.html", path))
        methods = method_rows(row)
        content = listing(link(f"{method.lower()}.html", method) for method in sorted(methods))
        if not methods:
            content = "<p>The catalogue has an endpoint entry with no method-specific evidence.</p>"
        sources = listing(link(url, "Vendor endpoint reference") for url in native_links(row))
        page(f"rest/{route}/index.html", path, content + sources, "../../index.html")
        for method, evidence in sorted(methods.items()):
            body = f"<p>{METHODS.get(method, 'Native HTTP method.')}</p>"
            if method == "GET" and path in REST_READS:
                kind, fields = REST_READS[path]
                example = (
                    'set driver [dict create kind rest host bigip.example.net username reader password $password]\n'
                    f'set id [dict create authority east partition Common kind {kind} name /Common/example]\n'
                    f'::bigip::observe [dict create driver $driver id $id fields {{{fields}}}]'
                )
                body += f"<h2>Tcl managed projection</h2><pre><code>{escape(example)}</code></pre>"
            else:
                body += "<p>Tcl availability: reference only.</p>"
            body += "<h2>Method evidence</h2>" + listing(escape(item) for item in sorted(set(evidence)))
            page(f"rest/{route}/{method.lower()}.html", f"{method} {path}", body + sources, "index.html")
    for group, routes in sorted(groups.items()):
        page(f"rest/{group}.html", f"iControl REST {group}", listing(routes), "index.html")
    body = (
        "<p>Use the route page to find a method and its recorded evidence. "
        "An exercised method can have returned an error. Live writes remain disabled.</p>"
        + listing(link(f"{group}.html", f"{group} ({len(routes)} routes)") for group, routes in sorted(groups.items()))
    )
    page("rest/index.html", "iControl REST endpoint reference", body, "../index.html")


def render_tmsh(root, page):
    modules = defaultdict(list)
    inventory = root / "docs/reference/tmsh-v17-topics.tsv"
    for line in inventory.read_text().splitlines():
        if line.startswith("#"):
            continue
        path, title = line.split("\t", 1)
        _, module, filename = path.split("/")
        modules[module].append(link(f"topics/{module}/{filename}", title))
        body = "<p>" + link(urljoin(TMSH, path), "F5 syntax, options and examples") + "</p>"
        if title in TMSH_READS:
            kind, fields = TMSH_READS[title]
            body += (
                f"<h2>Tcl managed list</h2><p>The SSH adaptor reads <code>tmsh list {escape(title)}</code> "
                f"for one qualified object.</p><pre><code>{escape(read_example(kind, fields))}</code></pre>"
            )
        else:
            body += "<p>Tcl availability: reference only.</p>"
        page(f"tmsh/topics/{module}/{filename}", title, body, f"../../{module}.html")
    for module, topics in sorted(modules.items()):
        page(f"tmsh/{module}.html", f"tmsh {module}", listing(topics), "index.html")
    page(
        "tmsh/index.html", "tmsh command and topic reference",
        "<p>Browse the public F5 v17 command and topic inventory by module. "
        "Each topic links to the vendor syntax and indicates the Tcl managed call where available.</p>"
        + listing(link(f"{module}.html", f"{module} ({len(topics)} topics)") for module, topics in sorted(modules.items())),
        "../index.html",
    )


def render_objects(root, page):
    text = (root / "rust/tcl-bigip-rest/src/lifecycle.rs").read_text()
    variants = re.search(r"pub enum Kind \{([^}]+)\}", text).group(1).split(",")
    kinds = {re.sub(r"(?<!^)(?=[A-Z])", "_", variant.strip()).lower()
             for variant in variants if variant.strip()}
    if kinds != OBJECTS.keys():
        raise ValueError(f"Update Tcl managed object reference for {sorted(kinds ^ OBJECTS.keys())}")
    for kind, (name, authority, fields) in OBJECTS.items():
        authority_id = {"LTM": "east", "GTM": "dns", "AFM": "firewall", "Advanced WAF": "waf"}[authority]
        body = (
            f"<p>{escape(fields)}</p><p>Authority type: {authority}.</p>"
            "<h2>Managed identity</h2><pre><code>"
            f"dict create authority {authority_id} partition Common kind {kind} name /Common/example"
            "</code></pre>"
            "<p>Use this dictionary as the object ID in an observation or estate manifest.</p>"
        )
        page(f"objects/{kind.replace('_', '-')}.html", name, body, "index.html")
    page(
        "objects/index.html", "Managed BIG-IP objects",
        listing(link(f"{kind.replace('_', '-')}.html", row[0]) for kind, row in OBJECTS.items()),
        "../index.html",
    )


def render(root, write):
    count = 0

    def page(path, title, body, parent):
        nonlocal count
        write(path, title, f'<p>{link(parent, "Reference index")}</p><h1>{escape(title)}</h1>{body}')
        count += 1

    render_rest(root, page)
    render_tmsh(root, page)
    render_objects(root, page)
    return count
