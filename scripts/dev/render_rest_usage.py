# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Language call examples and vendor property metadata for REST manuals."""

from html import escape
import json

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


def examples(path, method, language):
    if method not in READ_METHODS:
        return '<h2>Binding availability</h2><p>The bindings allow GET, HEAD and OPTIONS. This method is an appliance-side operation listed for reference.</p>'
    parameters = [
        "/Common/checkout" if n == 0 else "/Common/member"
        for n, segment in enumerate(part for part in path.split("/") if part.startswith(("{", "<")))
    ]
    virtual_list = method == "GET" and path == VIRTUAL
    query = " {}"
    if virtual_list:
        query = " [dict create {$select} name,partition,destination,pool {$top} 10]"
    tcl_parameters = f"[list {' '.join(parameters)}]" if parameters else "{}"
    tcl = (
        "package require bigip::binding\n"
        "set driver [::bigip::IControlRest new [dict create host ltm.example.net username reader password $password]]\n"
        "set adaptor [::bigip::Adaptor new $driver]\n"
        "try {\n"
        f"    set reply [$adaptor rest_inspect {method} {{{path}}} {tcl_parameters}{query}]\n"
        "} finally {\n"
        "    $adaptor destroy\n"
        "    $driver destroy\n"
        "}\n"
        "puts [dict get $reply status]"
    )
    if virtual_list:
        tcl += (
            "\nif {[dict get $reply status] != 200 || [dict get $reply encoding] ne \"json\"} {\n"
            "    error [dict get $reply body]\n"
            "}\n"
            "set body [dict get $reply body]\n"
            "if {[dict exists $body code] && [dict exists $body message]} {\n"
            "    error [dict get $body message]\n"
            "}\n"
            "if {[dict exists $body items]} {\n"
            "    foreach item [dict get $body items] {\n"
            "        puts [dict filter $item key name partition destination pool]\n"
            "    }\n"
            "}"
        )
    else:
        tcl += "\nputs [dict get $reply body]"
    arguments = "".join(f", {json.dumps(value)}" for value in parameters).removeprefix(", ")
    go_options = f"    Parameters: []string{{{arguments}}},\n" if parameters else ""
    python_options = f", parameters=[{arguments}]" if parameters else ""
    if virtual_list:
        go_options += '    Query: map[string]string{"$select": "name,partition,destination,pool", "$top": "10"},\n'
        python_options += ', query={"$select": "name,partition,destination,pool", "$top": "10"}'
    go = (
        "reply, err := (bigip.Client{}).InspectREST(ctx, bigip.RESTInspection{\n"
        '    Driver: bigip.ReadDriver{Kind: bigip.RESTDriver, Host: "ltm.example.net",\n'
        '        Username: "reader", Password: password},\n'
        f'    Method: "{method}", Route: {json.dumps(path)},\n{go_options}'
        "})"
    )
    python = (
        "from f5orchestrator import drivers, estate\n\n"
        'driver = drivers.IControlRest("ltm.example.net", "reader", password)\n'
        f'reply = estate.inspect_rest(driver, "{method}", {json.dumps(path)}{python_options})\n'
        'print(reply["status"], reply["body"])'
    )
    body = (
        "<h2>Call this route</h2><p>Supply the management host and your own credentials. "
        "Replace example keys with the object's natural key. <code>status</code> is the native "
        "HTTP status. Check it and the response body for appliance errors, including errors "
        "in a successful HTTP response.</p>"
    )
    if parameters:
        body += "<p><code>parameters</code> binds each template segment in order. Pass qualified names unescaped.</p>"
    if virtual_list:
        body += (
            "<p><code>$select</code> projects the named item fields. <code>$top</code> limits "
            "the page. This example reads one page. BIG-IP can omit a field for an item, "
            "so Tcl prints only the fields that were returned.</p>"
        )
    return body + code(language, {"Tcl": tcl, "Go": go, "Python": python}[language])
