# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

from html import escape
from pathlib import Path
import re
import tomllib

from docutils import nodes

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc", "sphinx.ext.autosummary", "sphinx.ext.graphviz"]
graphviz_output_format = "svg"
autosummary_generate = True

# Give classes distinct filenames on case-insensitive filesystems. Keep the
# function URLs used by the published guides.
autosummary_filename_map = {
    "bigip_control.profile.Replay": "bigip_control.profile.Replay-class",
    "bigip_control.driver.declared.Applications": "bigip_control.driver.declared.Applications-class",
    "bigip_control.driver.declared.Check": "bigip_control.driver.declared.Check-class",
    "bigip_control.driver.declared.Plan": "bigip_control.driver.declared.Plan-class",
}

exclude_patterns = ["_templates"]
templates_path = ["_templates"]
html_static_path = ["_static"]

# The published site sets bigip_manual_root to a relative path. A separate build links to the web.
def configure_catalogue_links(app, config):
    root = config.bigip_manual_root
    config.rst_epilog = "\n".join(
        f".. _{name}: {root}{path}" for name, path in {
            "All language manuals": "index.html",
            "Python management guide": "bindings/python/docs/index.html",
            "Adaptor, estate and application walkthrough": "bindings/python/docs/layers.html",
            "iControl REST routes": "reference/python/rest/index.html",
            "tmsh topics": "reference/python/tmsh/index.html",
            "Managed object examples": "reference/python/objects/index.html",
            "iRule profiling examples": "bindings/python/docs/profiling.html",
        }.items()
    )


# These names are imported for type checks only. Sphinx reads the annotations at run time, and
# without the names it takes "Object" and "Observation" as text that fits more than one class.
def add_type_names():
    import bigip_control
    from bigip_control.model import _kinds

    for name in ("FieldState", "Key", "Observation", "Transaction"):
        setattr(_kinds, name, getattr(bigip_control, name))


def add_glossary_hover(app, document, page):
    if page != "api/bigip_control.estate.ObservedObject":
        return

    definitions = {}
    glossary = app.env.get_doctree("glossary")
    for item in glossary.findall(nodes.definition_list_item):
        definition = item.next_node(nodes.definition)
        if definition is not None:
            for term in item.findall(nodes.term):
                definitions.update(
                    (anchor, " ".join(definition.astext().split())) for anchor in term["ids"]
                )

    for link in document.findall(nodes.reference):
        path, _, anchor = link.get("refuri", "").partition("#")
        if path.endswith("glossary.html") and anchor in definitions:
            link["reftitle"] = definitions[anchor]


def link_observed_object_example(app, page, _template, context, _doctree):
    if page != "api/bigip_control.estate.ObservedObject":
        return

    links = tomllib.loads(Path(__file__).with_name("observed-object-links.toml").read_text())["code"]
    example = re.compile(
        r'(<div\b(?=[^>]*\bid="observed-object-python-example")[^>]*>.*?<pre>)'
        r'(.*?)(</pre>)',
        re.DOTALL,
    )
    identifier = re.compile(
        r'(?P<dot><span class="o">\.</span>)?'
        r'(?P<token><span class="n[cfnab]?">(?P<name>[A-Za-z_]\w*)</span>)'
    )

    def link_token(match):
        dot, token, name = match.groups()
        reference = (links.get(f".{name}") if dot else None) or links.get(name)
        if reference is None:
            return match[0]
        symbol, _, member = reference.partition("#")
        symbol = f"bigip_control.{symbol}"
        target = app.builder.get_relative_uri(page, f"api/{symbol}")
        anchor = f"{symbol}.{member}" if member else symbol
        href = escape(f"{target}#{anchor}", quote=True)
        return (dot or "") + f'<a class="reference internal" href="{href}">{token}</a>'

    def link_block(match):
        return match[1] + identifier.sub(link_token, match[2]) + match[3]

    context["body"], count = example.subn(link_block, context["body"])
    if count != 1:
        raise ValueError("Expected one ObservedObject Python example in the native reference")


def setup(app):
    add_type_names()
    app.add_css_file("observed-object.css")
    app.add_config_value("bigip_manual_root", "https://bitwisecook.github.io/bigip-control-rs/", "env")
    app.connect("config-inited", configure_catalogue_links)
    app.connect("doctree-resolved", add_glossary_hover)
    app.connect("html-page-context", link_observed_object_example)
