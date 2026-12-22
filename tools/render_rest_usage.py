# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Call examples for each language, and the property metadata of the REST manuals."""

from functools import lru_cache
from html import escape
import json
import html_rewrite
from shlex import join

from manual_examples import REST_ENV, example_block, go_client, python_driver, tcl_read

VIRTUAL = "/mgmt/tm/ltm/virtual"
READ_METHODS = {"GET", "HEAD", "OPTIONS"}

ITEM_FIELDS = {
    "name": ("string", "Name of the object, without its partition and folder."),
    "partition": ("string", "Administrative partition."),
    "subPath": ("string", "Folder below the partition, if there is one."),
    "fullPath": ("string", "Full name of the object, with its partition and folders."),
    "kind": ("string", "Native response kind. It identifies the type of the resource."),
    "generation": ("integer", "Revision of the object on the device. You can compare it when you read the object again. It does not make a write conditional."),
    "selfLink": ("string", "The response's native resource URI."),
}

COLLECTION_FIELDS = {
    "items": ("list", "Resources in this page."),
    "kind": ("string", "Native collection kind."),
    "selfLink": ("string", "URI of this collection result."),
    "nextLink": ("string", "URI of the next page, if there is one."),
    "totalItems": ("integer", "Number of items, if the endpoint supplies it."),
    "startIndex": ("integer", "Index of the first item in this page, if the endpoint supplies it."),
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
        f'route, err := rest.NewRoute(client, driver, {json.dumps(path)}{route_args})\n'
        'if err != nil {\n\tlog.Fatal(err)\n}\n'
        f'reply, err := route.{method.title()}(context.Background(), {go_query})\n'
        'if err != nil {\n\tlog.Fatal(err)\n}\n'
        'result := struct { Status int; Body string }{reply.StatusCode, string(reply.Body)}',
        packages=("net/url",) if virtual_list else (),
    )
    python = (
        "import os\nfrom bigip_control import Connection, Providers, RestDriver, adaptor\n\n"
        'providers = Providers(credentials=lambda authority, account: os.environ["BIGIP_PASSWORD"])\n'
        f"appliance = adaptor.Adaptor(driver={python_driver()}, providers=providers)\n"
        f"reply = appliance.rest[{json.dumps(path)}].{method.lower()}({python_options.removeprefix(', ')})\n"
        "print(reply.status, reply.content)"
    )
    return parameters, virtual_list, {"Tcl": tcl, "Go": go, "Python": python}


INSPECTION_PROGRAMS = {
    "Rust": (
        "crates/control/examples/inspect_rest.rs",
        ["cargo", "run", "--locked", "-p", "bigip-control", "--example", "inspect_rest", "--"],
    ),
    "JavaScript": ("bindings/js/examples/driver/inspect_rest.mjs", ["node", "bindings/js/examples/driver/inspect_rest.mjs"]),
    "TypeScript": ("bindings/js/examples/driver/inspect_rest.mts", ["npx", "tsx", "bindings/js/examples/driver/inspect_rest.mts"]),
    "Ruby": ("bindings/ruby/examples/driver/inspect_rest.rb", ["ruby", "-I", "bindings/ruby/lib", "bindings/ruby/examples/driver/inspect_rest.rb"]),
    "C": ("bindings/c/examples/driver/inspect_rest.c", ["./c_inspect_rest"]),
    "C++": ("bindings/cpp/examples/driver/inspect_rest.cpp", ["./cpp_inspect_rest"]),
    "Java": (
        "bindings/java/examples/driver/BigipInspectRest.java",
        ["java", "--enable-native-access=ALL-UNNAMED", "-Djava.library.path=target/inspect-java/jni",
         "-cp", "target/inspect-java/classes", "bindings/java/examples/driver/BigipInspectRest.java"],
    ),
}

def native_example_setup(language, source, executable):
    library = '"${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a"'
    if language in {"C", "C++"}:
        compiler = "cc -std=c11" if language == "C" else "c++ -std=c++17"
        build = f"{compiler} -Ibindings {source} {library} -lpthread -ldl -lm -o {executable}"
    elif language == "Java":
        classes = "target/inspect-java/classes"
        build = (f"python3 tools/java_binding.py {classes} target/inspect-java/jni {library}\n"
                 f"javac -cp {classes} -d {classes} bindings/java/examples/BigipConnect.java")
    elif language == "Ruby":
        build = f"python3 tools/ruby_binding.py {library}"
    elif language in {"JavaScript", "TypeScript"}:
        build = f"python3 tools/node_binding.py {library}"
    else:
        return ""
    return f"make setup\ncargo build --locked -p bigip-control-c\n{build}\n"


def reference_slug(language):
    return "cpp" if language == "C++" else language.lower()


@lru_cache(maxsize=len(INSPECTION_PROGRAMS))
def inspection_source(root, language):
    source, _ = INSPECTION_PROGRAMS[language]
    rendered = example_block(language, (root / source).read_text(encoding="utf-8"), anchor=reference_slug(language))
    # Each method page contains this block. Whitespace has no colour, thus its spans only make the pages larger.
    return html_rewrite.unwrap(rendered, "span", "w")


def inspect_arguments(path, method):
    args = [method, path, *example_parameters(path)]
    if method == "GET" and path == VIRTUAL:
        args += ["--", "$select=name,partition,destination,pool", "$top=10"]
    return args


def inspection_example(root, path, method, language):
    source, runner = INSPECTION_PROGRAMS[language]
    command = runner + inspect_arguments(path, method)
    shell = native_example_setup(language, source, runner[0]) + join(command)
    return (
        f"<h2>Call this route</h2><p>{REST_ENV} Run the program from the repository root. "
        "Replace the example resource keys with the full keys of your objects. "
        "The program prints the native HTTP status, the headers and the body. Examine the status "
        "and the response before you use the result.</p>"
        f"<pre><code>{escape(shell)}</code></pre>"
        + inspection_source(root, language)
    )


def examples(path, method, language, *, root):
    if method not in READ_METHODS:
        return '<h2>Binding availability</h2><p>The bindings allow GET, HEAD and OPTIONS. This method is an operation of the device, and the page is for reference only.</p>'
    if language in INSPECTION_PROGRAMS:
        return inspection_example(root, path, method, language)
    parameters, virtual_list, programs = example_programs(path, method)
    body = (
        f"<h2>Call this route</h2><p>{REST_ENV} "
        "Replace the example keys with the keys of your object. <code>status</code> is the native "
        "HTTP status. Examine it and the response body for errors. A response with a successful "
        "HTTP status can also contain an error.</p>"
    )
    if parameters:
        body += "<p><code>parameters</code> gives one value for each segment of the template, in order. Do not escape full names.</p>"
    if virtual_list:
        body += (
            "<p><code>$select</code> selects the fields of each item. <code>$top</code> limits "
            "the size of the page. This example reads one page. BIG-IP can leave out fields of an item.</p>"
        )
    return body + example_block(language, programs[language])
