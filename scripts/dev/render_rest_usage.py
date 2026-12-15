# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Language call examples and vendor property metadata for REST manuals."""

from functools import lru_cache
from html import escape
import json
import re
from shlex import join

from manual_examples import REST_ENV, example_block, go_client, python_driver, tcl_read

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


def example_parameters(path):
    return [
        "/Common/checkout" if n == 0 else "/Common/member"
        for n, _ in enumerate(part for part in path.split("/") if part.startswith(("{", "<")))
    ]


def example_programs(path, method):
    parameters = example_parameters(path)
    virtual_list = method == "GET" and path == VIRTUAL
    query = " {}"
    if virtual_list:
        query = " [dict create {$select} name,partition,destination,pool {$top} 10]"
    tcl_parameters = f"[list {' '.join(parameters)}]" if parameters else "{}"
    tcl = tcl_read(
        f"set route [$adaptor route {{{path}}}]\n"
        f"set reply [$route {method.lower()} {tcl_parameters}{query}]\n"
        "puts [$reply status]\n"
        "puts [$reply body]"
    )
    arguments = ", ".join(json.dumps(value) for value in parameters)
    python_options = f", {arguments}" if parameters else ""
    route_args = f", {arguments}" if parameters else ""
    go_query = "nil"
    if virtual_list:
        go_query = 'url.Values{"$select": {"name,partition,destination,pool"}, "$top": {"10"}}'
        python_options += ', select=("name", "partition", "destination", "pool"), top=10'
    go = go_client(
        'appliance := client.Adaptor("east", driver)\n'
        f'route, err := appliance.Route({json.dumps(path)}{route_args})\n'
        'if err != nil {\n\tlog.Fatal(err)\n}\n'
        f'reply, err := route.{method.title()}(context.Background(), {go_query})\n'
        'if err != nil {\n\tlog.Fatal(err)\n}\n'
        'result := struct { Status int; Body string }{reply.StatusCode, string(reply.Body)}',
        packages=("net/url",) if virtual_list else (),
    )
    python = (
        "import os\nfrom f5orchestrator import adaptor, drivers\n\n"
        f"appliance = adaptor.Adaptor(driver={python_driver()})\n"
        f"reply = appliance.rest[{json.dumps(path)}].{method.lower()}({python_options.removeprefix(', ')})\n"
        "print(reply.status, reply.content)"
    )
    return parameters, virtual_list, {"Tcl": tcl, "Go": go, "Python": python}


INSPECTION_PROGRAMS = {
    "Rust": (
        "rust/tcl-bigip-rest/examples/inspect_rest.rs",
        ["cargo", "run", "--locked", "-p", "tcl-bigip-rest", "--example", "inspect_rest", "--"],
    ),
    "JavaScript": ("wrapper/examples/javascript_inspect_rest.mjs", ["node", "wrapper/examples/javascript_inspect_rest.mjs"]),
    "TypeScript": ("wrapper/examples/typescript_inspect_rest.mts", ["npx", "tsx", "wrapper/examples/typescript_inspect_rest.mts"]),
    "Ruby": ("wrapper/examples/ruby_inspect_rest.rb", ["ruby", "-I", "wrapper/ruby/lib", "wrapper/examples/ruby_inspect_rest.rb"]),
    "C": ("wrapper/examples/c_inspect_rest.c", ["./c_inspect_rest"]),
    "C++": ("wrapper/examples/cpp_inspect_rest.cpp", ["./cpp_inspect_rest"]),
    "Java": (
        "wrapper/examples/BigipInspectRest.java",
        ["java", "--enable-native-access=ALL-UNNAMED", "-Djava.library.path=target/inspect-java/jni",
         "-cp", "target/inspect-java/classes", "wrapper/examples/BigipInspectRest.java"],
    ),
}

NATIVE_INSPECTION_SETUP = {
    "C": 'cc -std=c11 -Iwrapper wrapper/examples/c_inspect_rest.c "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a" -lpthread -ldl -lm -o c_inspect_rest',
    "C++": 'c++ -std=c++17 -Iwrapper wrapper/examples/cpp_inspect_rest.cpp "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a" -lpthread -ldl -lm -o cpp_inspect_rest',
    "Java": 'python3 scripts/dev/java_wrapper.py target/inspect-java/classes target/inspect-java/jni "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a"',
}


def reference_slug(language):
    return "cpp" if language == "C++" else language.lower()


@lru_cache(maxsize=len(INSPECTION_PROGRAMS))
def inspection_source(root, language):
    source, _ = INSPECTION_PROGRAMS[language]
    rendered = example_block(language, (root / source).read_text(encoding="utf-8"), anchor=reference_slug(language))
    # Every method page carries an inline copy. Invisible whitespace has no token colour to preserve.
    return re.sub(r'<span class="w">([ \t\n]+)</span>', r"\1", rendered)


def inspect_arguments(path, method):
    args = [method, path, *example_parameters(path)]
    if method == "GET" and path == VIRTUAL:
        args += ["--", "$select=name,partition,destination,pool", "$top=10"]
    return args


def inspection_example(root, path, method, language):
    _, runner = INSPECTION_PROGRAMS[language]
    command = runner + inspect_arguments(path, method)
    bridge = " Put bigip-control-bridge on PATH." if language in {"JavaScript", "TypeScript", "Ruby"} else ""
    setup = NATIVE_INSPECTION_SETUP.get(language)
    shell = f"make setup\ncargo build --locked -p bigip-control-c\n{setup}\n" if setup else ""
    shell += join(command)
    return (
        f"<h2>Call this route</h2><p>{REST_ENV}{bridge} Run from the repository root. "
        "Replace the example resource keys with qualified keys for your appliance. "
        "The program prints the native HTTP status, headers and body. Check the status "
        "and appliance response before using the result.</p>"
        f"<pre><code>{escape(shell)}</code></pre>"
        + inspection_source(root, language)
    )


def examples(path, method, language, *, root):
    if method not in READ_METHODS:
        return '<h2>Binding availability</h2><p>The bindings allow GET, HEAD and OPTIONS. This method is an appliance-side operation listed for reference.</p>'
    if language in INSPECTION_PROGRAMS:
        return inspection_example(root, path, method, language)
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
    return body + example_block(language, programs[language])
