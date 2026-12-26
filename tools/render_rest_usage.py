# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Call examples for each language, and the property metadata of the REST manuals."""

import ast
from functools import lru_cache
from html import escape
import json
import html_rewrite
from shlex import join

from manual_examples import REST_ENV, example_block, python_example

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


INSPECTION_PROGRAMS = {
    "Rust": (
        "crates/control/examples/inspect_rest.rs",
        ["cargo", "run", "--locked", "-p", "bigip-control", "--example", "inspect_rest", "--"],
    ),
    "JavaScript": ("bindings/js/examples/driver/inspect_rest.mjs", ["node", "bindings/js/examples/driver/inspect_rest.mjs"]),
    "TypeScript": ("bindings/js/examples/driver/inspect_rest.mts", ["node", "bindings/js/examples/driver/inspect_rest.mts"]),
    "Ruby": ("bindings/ruby/examples/driver/inspect_rest.rb", ["ruby", "-I", "bindings/ruby/lib", "bindings/ruby/examples/driver/inspect_rest.rb"]),
    "C": ("bindings/c/examples/driver/inspect_rest.c", ["./c_inspect_rest"]),
    "C++": ("bindings/cpp/examples/driver/inspect_rest.cpp", ["./cpp_inspect_rest"]),
    "Java": (
        "bindings/java/examples/driver/BigipInspectRest.java",
        ["java", "--enable-native-access=ALL-UNNAMED", "-Djava.library.path=target/inspect-java/jni",
         "-cp", "target/inspect-java/classes", "bindings/java/examples/driver/BigipInspectRest.java"],
    ),
    "Go": ("bindings/go/examples/driver/inspect-rest/main.go", ["go", "run", "-C", "bindings/go/examples", "./driver/inspect-rest"]),
    "Python": ("bindings/python/examples/driver/inspect_rest.py", ["python", "bindings/python/examples/driver/inspect_rest.py"]),
    "Tcl": ("bindings/tcl/examples/driver/inspect_rest.tcl", ["tclsh", "bindings/tcl/examples/driver/inspect_rest.tcl"]),
}

PYTHON_MANUAL_SETUP = "Install the Python wheel for this SDK release, then run from the root of the Python manual or source checkout."
TCL_SETUP = 'make tcl\nexport BIGIP_TCL_PACKAGE_DIR="$PWD/dist/tcl"\n'


def native_example_setup(language, source, executable):
    if language == "Tcl":
        return TCL_SETUP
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
    elif language == "Go":
        build = f"cp {library} bindings/go/adaptor/native/libbigip-control.a"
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
    arguments = inspect_arguments(path, method)
    command = runner + arguments
    shell = native_example_setup(language, source, runner[0]) + join(command)
    if language == "Python":
        parameters = arguments[2:]
        query = {}
        if "--" in parameters:
            separator = parameters.index("--")
            query = dict(item.split("=", 1) for item in parameters[separator + 1:])
            parameters = parameters[:separator]
        call = [repr(parameter) for parameter in parameters]
        if query:
            call.append(f"query={query!r}")
        snippet = (
            "from bigip_control.driver.rest import Route\n\n"
            f"route = Route(driver, {path!r}, providers=providers)\n"
            f"reply = route.{method.lower()}({', '.join(call)})\n"
            "print(reply.status)\n"
        )
        return (
            f"<h2>Call this route</h2><p>{REST_ENV} {PYTHON_MANUAL_SETUP}</p>"
            "<p>The excerpt uses a configured <code>RestDriver</code> and credential providers. "
            "Replace the example resource keys with the keys of your objects.</p>"
            f"<pre><code>{escape(shell)}</code></pre>"
            "<p>The complete program prints the returned HTTP status, headers and body. "
            "Check the status before you use the body.</p>"
            + python_example("driver/inspect_rest.py", snippet)
        )
    return (
        f"<h2>Call this route</h2><p>{REST_ENV} Run the program from the repository root. "
        "Replace the example resource keys with the full keys of your objects. "
        "The program prints the native HTTP status, the headers and the body. Examine the status "
        "and the response before you use the result.</p>"
        f"<pre><code>{escape(shell)}</code></pre>"
        + inspection_source(root, language)
    )


@lru_cache(maxsize=3)
def python_route_definition(root, method):
    source = root / "bindings/python/python/bigip_control/driver/rest.py"
    tree = ast.parse(source.read_text())
    route = next(node for node in tree.body if isinstance(node, ast.ClassDef) and node.name == "Route")
    function = next(node for node in route.body if isinstance(node, ast.FunctionDef) and node.name == method.lower())
    arguments = function.args
    arguments.args = arguments.args[1:]
    signature = f"route.{function.name}({ast.unparse(arguments)}) -> {ast.unparse(function.returns)}"
    return (
        '<h2 id="python-definition">Python definition</h2>'
        '<p><code>from bigip_control.driver.rest import Route</code></p>'
        f'<pre><code>{escape(signature)}</code></pre>'
        '<p>Supply each path parameter in template order. The call waits for a response. '
        'It returns the status even if the device refuses the request.</p>'
    )


def examples(path, method, language, *, root):
    if method not in READ_METHODS:
        if language == "Python":
            return ('<h2>Binding availability</h2><p>The Python route interface exposes GET, HEAD and OPTIONS. '
                    'This method describes a native device operation. Use the checked adaptor '
                    'transaction workflow for supported managed writes.</p>')
        return '<h2>Binding availability</h2><p>The bindings allow GET, HEAD and OPTIONS. This method is an operation of the device, and the page is for reference only.</p>'
    return inspection_example(root, path, method, language)
