# SPDX-License-Identifier: MIT

"""Add Python navigation, examples and system context to generated catalogue pages."""

from html import escape
import re

MANUAL = "bindings/python/docs"
ARCHITECTURE = "docs/design"
GLOSSARY = "python-api/glossary.html"

# Each family uses the same component names in its manual and contextual diagram.
FAMILIES = {
    "rest": (
        "Python uses the route template to make a read-only request over HTTPS. The native reply retains HTTP status, headers and body.",
        f"{MANUAL}/reference/adaptor/rest.html", "driver.rest.Route", "Route", "iControl REST", "HTTP reply",
        ("Connection", "Providers", "RestDriver", "driver.rest.Route"),
    ),
    "tmsh": (
        "The managed adaptor uses a tmsh driver to read supported objects. An observation retains the evidence returned by the source.",
        f"{MANUAL}/reference/adaptor/ssh.html", "Device", "Device", "tmsh driver", "Observation",
        ("Adaptor", "Connection", "Providers", "Device"),
    ),
    "archive": (
        "The archive driver reads a saved snapshot through the adaptor. An observation describes evidence in that file.",
        f"{MANUAL}/reference/adaptor/archive.html", "ArchiveDriver", "ArchiveDriver", "Saved snapshot", "Observation",
        ("Adaptor", "ArchiveDriver", "Connection", "model.ltm.Virtual"),
    ),
    "objects": (
        "The adaptor loads fields and links into a typed view. Read its observations to check which data the source established.",
        f"{MANUAL}/adaptor.html", "View", "View", "Managed object", "Observation",
        ("Adaptor", "Connection", "Providers", "model.ltm.Pool", "model.ltm.Virtual"),
    ),
}

SCRIPT = re.compile(r'href="python-example:(bindings/python/examples/[a-z_0-9/]+\.py)"')
OBSERVATION = re.compile(r"\b[Oo]bservations?\b")
HEADING = re.compile(r"<h2>([^<]+)</h2>")
# Pygments puts Python names in these spans. Strings, comments and plain text stay intact.
FIELD = re.compile(r'<tr>(<th scope="row"><code>([^<]+)</code></th>)')
NAME = re.compile(r'(<span class="(?:n|nn|nc|nf|nb)">)([A-Za-z_]\w*)(</span>)')


def link(url, label):
    return f'<a href="{escape(url, quote=True)}">{escape(label)}</a>'


def diagram(source, stages):
    nodes = []
    for index, (label, destination) in enumerate(stages):
        x = index * 190
        nodes.append(
            f'<a href="{escape(destination, quote=True)}" aria-label="{escape(label, quote=True)}">'
            f'<rect x="{x + 2}" y="3" width="157" height="42" rx="5" fill="#e7f0ff" stroke="#3c5986"/>'
            f'<text x="{x + 80}" y="29" text-anchor="middle" fill="#162745">{escape(label)}</text></a>'
        )
        if index + 1 < len(stages):
            nodes.append(f'<path d="M{x + 162} 24h24m-6 -5 6 5-6 5" fill="none" stroke="currentColor"/>')
    return (
        '<figure id="system-diagram"><svg viewBox="0 0 542 49" width="542" style="max-width:100%;height:auto"'
        ' xmlns="http://www.w3.org/2000/svg" aria-labelledby="system-diagram-title">'
        f'<title id="system-diagram-title">{escape(source)}</title>{"".join(nodes)}</svg>'
        '<figcaption>Python interface, data source, and result. Select a step to open its reference.</figcaption></figure>'
    )


def decorate(path, body, site_link, native_link):
    family = path.split("/", 1)[0]
    if family not in FAMILIES:
        return body + f'<p>{link(site_link(f"{MANUAL}/index.html"), "Python management guide")}</p>'
    purpose, manual, symbol, entry, carrier, output, examples = FAMILIES[family]
    reference = site_link(manual)
    body = SCRIPT.sub(lambda match: f'href="{escape(site_link(match[1]), quote=True)}"', body)
    if native_link is not None:
        interface = native_link(symbol)
        architecture = site_link(f"{ARCHITECTURE}/layers.html#layers")
        evidence = site_link(f"{GLOSSARY}#term-Observation") if output == "Observation" else reference
        if output == "Observation":
            purpose = OBSERVATION.sub(lambda match: link(evidence, match[0]), purpose, count=1)
        terminology = f' · {link(site_link(GLOSSARY), "Glossary")}'
        destinations = {definition.rsplit(".", 1)[-1]: native_link(definition) for definition in examples}
        method = path.rsplit("/", 1)[-1].removesuffix(".html")
        if family == "rest" and method in {"get", "head", "options"}:
            entry = f"Route.{method}"
            interface = native_link(symbol, method)
            destinations[method] = interface

        def code_link(match):
            before, name, after = match.groups()
            return before + (link(destinations[name], name) if name in destinations else name) + after

        body = NAME.sub(code_link, body)
    else:
        interface = reference
        architecture = site_link("docs/guides/managed-appliance.html")
        evidence = reference
        terminology = ""
    if family == "rest" and path.endswith("/properties.html"):
        purpose = "Use these documented property definitions to interpret a native HTTP response. Confirm field availability against the device and version you read."

    def anchor(text):
        return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")

    def unique_field(match):
        name = anchor(match[2])
        count = fields.get(name, 0) + 1
        fields[name] = count
        identity = f"{name}-{count}" if count > 1 else name
        field_id = f"property-{identity}"
        return f'<tr id="{field_id}">{match[1]}'

    fields = {}
    if family == "rest":
        body = FIELD.sub(unique_field, body)
    body = HEADING.sub(lambda match: f'<h2 id="{anchor(match[1])}">{match[1]}</h2>', body)
    context = (
        '<h2 id="system-context">System context</h2>'
        f'<p>{purpose}</p>'
        f'{diagram(f"{entry} uses {carrier} and returns {output}", [(entry, interface), (carrier, reference), (output, evidence)])}'
        f'<p>{link(reference, "Python manual")} · {link(architecture, "Architecture")}{terminology}</p>'
    )
    marker = "<!-- catalogue-system-context -->"
    if marker in body:
        return body.replace(marker, context, 1)
    heading, separator, content = body.partition("</h1>")
    return heading + separator + context + content
