# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Language call examples and vendor property metadata for REST manuals."""

from html import escape
import json

from manual_examples import REST_ENV, go_read, python_driver, tcl_read

VIRTUAL = "/mgmt/tm/ltm/virtual"
READ_METHODS = {"GET", "HEAD", "OPTIONS"}

ITEM_FIELDS = {
    "name": ("string", "Leaf name of the object in its partition."),
    "partition": ("string", "Administrative partition."),
    "subPath": ("string", "Folder below the partition, when present."),
    "fullPath": ("string", "Qualified object name, including partition and folders."),
    "kind": ("string", "Native response kind used to identify the resource type."),
    "generation": ("integer", "Device revision marker, useful for readback. It is not a conditional write."),
    "selfLink": ("string", "The response's native resource URI."),
}

COLLECTION_FIELDS = {
    "items": ("list", "Resource dictionaries returned in this page."),
    "kind": ("string", "Native collection kind."),
    "selfLink": ("string", "URI representing this collection result."),
    "nextLink": ("string", "Continuation URI, when another page is advertised."),
    "totalItems": ("integer", "Reported item count, when supplied by the endpoint."),
    "startIndex": ("integer", "Index of the first returned item, when supplied."),
    "itemsPerPage": ("integer", "Reported page size, when supplied."),
}


def code(language, example):
    return f'<h3 id="{language.lower()}">{language}</h3><pre><code>{escape(example)}</code></pre>'


def response_table(fields):
    rows = "".join(
        f"<tr><th scope=\"row\"><code>{field}</code></th><td>{kind}</td><td>{meaning}</td></tr>"
        for field, (kind, meaning) in fields.items()
    )
    return "<table><thead><tr><th>Property</th><th>Type</th><th>Meaning</th></tr></thead><tbody>" + rows + "</tbody></table>"


def properties(rows, descriptions):
    result = []
    for name, kind, default, required, access in dict.fromkeys(map(tuple, rows)):
        cells = [f'<th scope="row"><code>{escape(name)}</code></th>']
        cells.extend(f"<td>{escape(value or '—')}</td>" for value in (kind, default, required, access))
        meaning = descriptions.get(name)
        cells.append(f"<td>{escape(meaning) if meaning else 'See the vendor property table.'}</td>")
        result.append("<tr>" + "".join(cells) + "</tr>")
    return (
        "<table><thead><tr><th>Property</th><th>Documented type</th><th>Default</th>"
        "<th>Required</th><th>Vendor access</th><th>Meaning</th></tr></thead><tbody>"
        + "".join(result) + "</tbody></table>"
    )


def example_programs(path, method):
    parameters = [
        "/Common/checkout" if n == 0 else "/Common/member"
        for n, segment in enumerate(part for part in path.split("/") if part.startswith(("{", "<")))
    ]
    virtual_list = method == "GET" and path == VIRTUAL
    query = " {}"
    if virtual_list:
        query = " [dict create {$select} name,partition,destination,pool {$top} 10]"
    tcl_parameters = f"[list {' '.join(parameters)}]" if parameters else "{}"
    tcl = tcl_read(
        f"set reply [$adaptor rest_inspect {method} {{{path}}} {tcl_parameters}{query}]\n"
        "puts $reply"
    )
    arguments = ", ".join(json.dumps(value) for value in parameters)
    go_options = f"    Parameters: []string{{{arguments}}},\n" if parameters else ""
    python_options = f", {arguments}" if parameters else ""
    if virtual_list:
        go_options += '    Query: map[string]string{"$select": "name,partition,destination,pool", "$top": "10"},\n'
        python_options += ', select=("name", "partition", "destination", "pool"), top=10'
    go = go_read(
        "client.InspectREST(context.Background(), bigip.RESTInspection{\n"
        f"    Driver: driver, Method: {json.dumps(method)}, Route: {json.dumps(path)},\n{go_options}"
        "})"
    )
    python = (
        "import os\nfrom f5orchestrator import adaptor, drivers\n\n"
        f"appliance = adaptor.Adaptor(driver={python_driver()})\n"
        f"reply = appliance.rest[{json.dumps(path)}].{method.lower()}({python_options.removeprefix(', ')})\n"
        "print(reply.status, reply.content)"
    )
    return parameters, virtual_list, {"Tcl": tcl, "Go": go, "Python": python}


def examples(path, method, language):
    if method not in READ_METHODS:
        return '<h2>Binding availability</h2><p>The bindings allow GET, HEAD and OPTIONS. This method is an appliance-side operation listed for reference.</p>'
    parameters, virtual_list, programs = example_programs(path, method)
    body = (
        f"<h2>Call this route</h2><p>{REST_ENV} "
        "Replace example keys with the object's natural key. <code>status</code> is the native "
        "HTTP status. Check it and the response body for appliance errors, including errors "
        "in a successful HTTP response.</p>"
    )
    if parameters:
        body += "<p><code>parameters</code> binds each template segment in order. Pass qualified names unescaped.</p>"
    if virtual_list:
        body += (
            "<p><code>$select</code> projects the named item fields. <code>$top</code> limits "
            "the page. This example reads one page. BIG-IP can omit fields from individual items.</p>"
        )
    return body + code(language, programs[language])
