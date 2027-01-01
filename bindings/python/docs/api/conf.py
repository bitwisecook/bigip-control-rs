# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

from html import escape
from inspect import isasyncgenfunction, iscoroutinefunction
import os
import json
from pathlib import Path
import re
import runpy
import shlex
import tomllib
from urllib.parse import urlsplit, urlunsplit

from docutils import nodes
from sphinx import addnodes
from sphinx.ext.autodoc import MethodDocumenter
from sphinx.ext.graphviz import graphviz

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc", "sphinx.ext.autosummary", "sphinx.ext.graphviz"]
graphviz_output_format = "svg"
autosummary_generate = True

# Give case-insensitive collisions distinct filenames without changing function URLs.
REFERENCE_LINKS = tomllib.loads(Path(__file__).with_name("reference-links.toml").read_text())
autosummary_filename_map = REFERENCE_LINKS["api_filenames"]
SYMBOL_BY_FILENAME = {filename: symbol for symbol, filename in autosummary_filename_map.items()}

exclude_patterns = ["_templates"]
templates_path = ["_templates"]
html_static_path = ["_static"]
html_theme = "bigip"
html_theme_path = ["_themes"]
# The index has more than 900 entries. A menu of all of them on each generated page takes most of the build time.
html_sidebars = {
    pattern: ["about.html", "searchfield.html", "localtoc.html", "relations.html"]
    for pattern in ("api/**", "catalogue/**")
}

# The published site sets bigip_manual_root to a relative path. A separate build links to the web.
def configure_catalogue_links(app, config):
    root = config.bigip_manual_root
    config.rst_epilog = "\n".join(
        f".. _{name}: {root}{path}" for name, path in {
            "All language manuals": "index.html",
            "Python management guide": "bindings/python/docs/index.html",
            "Python Getting Started": "bindings/python/docs/getting-started.html",
            "Adaptor, estate and application walkthrough": "bindings/python/docs/layers.html",
            "iControl REST routes": "reference/python/rest/index.html",
            "tmsh topics": "reference/python/tmsh/index.html",
            "Managed object examples": "reference/python/objects/index.html",
            "iRule profiling examples": "bindings/python/docs/profiling.html",
        }.items()
    )


# Sphinx inspects annotations at run time, so provide exact public types
# where the implementation imports them only for type checking.
def add_type_names():
    import bigip_control
    from bigip_control import baseline, preview
    from bigip_control.document import _documents
    from bigip_control.model import _kinds

    for name in ("FieldState", "Key", "Observation", "Transaction"):
        setattr(_kinds, name, getattr(bigip_control, name))
    _documents.View = bigip_control.View
    for module in (baseline, preview):
        module.FieldState, module.Key = bigip_control.FieldState, bigip_control.Key
    preview.FieldValue = int | str | bool | list[int | str | bool]


def format_generated_defaults(_app, _what, name, _obj, _options, lines):
    if name == "bigip_control.model.objects.Record":
        # The generic alias otherwise inherits the built-in dict constructor help.
        lines[:] = ["String keys and their values in a stored configuration record."]
        return
    if name.startswith(("bigip_control.model.", "bigip_control.document.")):
        # Empty catalogue strings otherwise become an empty reST literal.
        for index, line in enumerate(lines):
            lines[index] = line.replace("Default: ````.", "Default: an empty string.")


def collect_glossary_definitions(_app, env):
    """Read the glossary once after Sphinx has read the source documents."""
    definitions = {}
    glossary = env.get_doctree("glossary")
    for item in glossary.findall(nodes.definition_list_item):
        definition = item.next_node(nodes.definition)
        if definition is not None:
            summary = next(iter(definition.findall(nodes.paragraph)), definition)
            text = " ".join(summary.astext().split())
            for term in item.findall(nodes.term):
                definitions.update((anchor, text) for anchor in term["ids"])
    env.bigip_glossary_definitions = definitions


def link_published_designs(app, document, page):
    """Use the matching rendered design when a manual links to its source."""
    source = "https://github.com/bitwisecook/bigip-control-rs/blob/main/"
    root = app.config.bigip_manual_root
    if not urlsplit(root).scheme:
        depth = app.builder.get_target_uri(page).count("/")
        root = "../" * depth + root
    for link in document.findall(nodes.reference):
        target = link.get("refuri", "")
        if not target.startswith(source):
            continue
        url = urlsplit(target.removeprefix(source))
        if not url.path.startswith(("docs/design/", "docs/guides/")) or not url.path.endswith(".md"):
            continue
        rendered = root + url.path.removesuffix(".md") + ".html"
        link["refuri"] = urlunsplit(("", "", rendered, url.query, url.fragment))


def add_glossary_hover(app, document, _page):
    definitions = app.env.bigip_glossary_definitions
    for link in document.findall(nodes.reference):
        path, _, anchor = link.get("refuri", "").partition("#")
        if path.endswith("glossary.html") and anchor.startswith("term-") and anchor in definitions:
            link["reftitle"] = definitions[anchor]


def export_glossary_definitions(app, exception):
    if exception is None and app.builder.format == "html":
        path = Path(app.outdir) / "_static" / "glossary-definitions.json"
        path.write_text(json.dumps(app.env.bigip_glossary_definitions, ensure_ascii=False, sort_keys=True),
                        encoding="utf-8")


NATIVE_COVERAGE = tomllib.loads(Path(__file__).with_name("coverage.toml").read_text())
for family in NATIVE_COVERAGE["families"].values():
    local = {entry: Path(entry).name for entry in family.get("inputs", [])}
    command = Path(family["source"]).name if local else family["source"]
    args = (local.get(arg, arg) for arg in family.get("arguments", []))
    family["command"] = shlex.join(("python3", command, *args))


def staged_inventory(family):
    path = Path(__file__).with_name(f"generated_{family}.json")
    return json.loads(path.read_text()) if path.exists() else {}


GENERATED_WORDS = staged_inventory("words")
GENERATED_OBSERVATIONS = staged_inventory("observations")
GENERATED_EDITS = staged_inventory("edits")
async_source = Path(__file__).with_name("declared_async_methods.json")
DECLARED_ASYNC = frozenset(json.loads(async_source.read_text())) if async_source.exists() else frozenset()
autosummary_context = {
    "api_filenames": autosummary_filename_map,
    "native_coverage": NATIVE_COVERAGE,
    "generated_words": GENERATED_WORDS,
    "generated_observations": GENERATED_OBSERVATIONS,
    "generated_edits": GENERATED_EDITS,
}
IDENTIFIER = re.compile(
    r'(?P<dot><span class="o">\.</span>)?'
    r'(?P<token><span class="n[cfnab]?">(?P<name>[A-Za-z_]\w*)</span>)'
)


def link_reference_examples(app, page, _template, context, _doctree):
    examples = REFERENCE_LINKS["examples"].get(page, {})
    filename = page.removeprefix("api/")
    qualified = SYMBOL_BY_FILENAME.get(filename, filename)
    entity = NATIVE_COVERAGE["entities"].get(qualified)
    if entity and entity.get("effect") and not entity.get("example_id"):
        family_links = REFERENCE_LINKS["family_examples"][entity.get("link_map", entity["family"])]
        fragment = f"{filename.replace('.', '-').replace('_', '-').lower()}-{entity['example']}"
        examples = {**examples, fragment: family_links}
    if guide := NATIVE_COVERAGE.get("owning_guides", {}).get(qualified):
        fragment = f"python-owning-{qualified.rsplit('.', 1)[-1].lower()}-example"
        examples = {**examples, fragment: REFERENCE_LINKS["family_examples"][guide["link_map"]]}
    symbol = page.removeprefix("api/bigip_control.")
    observation = GENERATED_OBSERVATIONS.get(page.removeprefix("api/"))
    if observation:
        field = observation["property"]
        examples = {**examples, f"{observation['diagram']}-python-example": {
            observation["name"]: symbol,
            ".get": "View#get",
            f"observed.{field}": f"{symbol}#{field}",
        }}
    edit = GENERATED_EDITS.get(page.removeprefix("api/"))
    if edit:
        field, clear = edit["property"], edit["clear"]
        examples = {**examples, f"{edit['diagram']}-python-example": {
            edit["name"]: symbol,
            ".edit": "Transaction#edit",
            ".key": "Device#key",
            f"draft.{field}": f"{symbol}#{field}",
            f"draft.{clear}": f"{symbol}#{clear}",
        }}
    word = GENERATED_WORDS.get(page.removeprefix("api/"))
    if word:
        examples = {**examples, f"{word['diagram']}-python-example": {
            word["name"]: symbol,
            ".is_known": f"{symbol}#is_known",
        }}
    for fragment, links in examples.items():
        example = re.compile(
            rf'(<div\b(?=[^>]*\bid="{re.escape(fragment)}")[^>]*>.*?<pre>)(.*?)(</pre>)',
            re.DOTALL,
        )

        def link_block(block):
            previous_end = -1
            previous_name = ""

            def link_token(match):
                nonlocal previous_end, previous_name
                dot, token, name = match.groups()
                receiver = previous_name if previous_end == match.start() else ""
                previous_end, previous_name = match.end(), name
                scoped = links.get(f"{receiver}.{name}") if dot and receiver else None
                reference = scoped or (links.get(f".{name}") if dot else None) or links.get(name)
                if reference is None:
                    return match[0]
                symbol, _, member = reference.partition("#")
                symbol = f"bigip_control.{symbol}"
                filename = autosummary_filename_map.get(symbol, symbol)
                target = app.builder.get_relative_uri(page, f"api/{filename}")
                anchor = f"{symbol}.{member}" if member else symbol
                href = escape(f"{target}#{anchor}", quote=True)
                return (dot or "") + f'<a class="reference internal" href="{href}">{token}</a>'

            return block[1] + IDENTIFIER.sub(link_token, block[2]) + block[3]

        context["body"], count = example.subn(link_block, context["body"])
        if count != 1:
            raise ValueError(f"{page}: expected one Python example with anchor {fragment}")


class NativeMethodDocumenter(MethodDocumenter):
    """Use the declared Python call form for extension methods."""

    def add_directive_header(self, sig):
        super().add_directive_header(sig)
        if self.modname not in {"bigip_control", "bigip_control._native"}:
            return
        name = ".".join(("bigip_control", *self.objpath))
        obj = self.parent.__dict__.get(self.object_name, self.object)
        if name in DECLARED_ASYNC and not (iscoroutinefunction(obj) or isasyncgenfunction(obj)):
            self.add_line("   :async:", self.get_sourcename())


def omit_internal_constructor(_app, what, name, _object, _options, signature, _return):
    """Hide constructors that need a private record or a native graph node."""
    declared_errors = {"bigip_control.driver.declared.DeclarationError", "bigip_control.driver.declared.ApplyError"}
    if what == "exception" and (name.startswith("bigip_control.errors.") or name in declared_errors):
        return "", None
    if what == "class" and name.startswith("bigip_control.model.") and signature:
        constructor = signature.replace("'", "").replace('"', "")
        if constructor in {"(node: Node)", "(node: bigip_control._native.Node)"}:
            return "", None
    return None


ADAPTOR_REFERENCE_NAMES = {
    documented: public
    for public, documented in NATIVE_COVERAGE["aliases"].items()
    if public.startswith("bigip_control.adaptor.")
}


def add_adaptor_member_aliases(app, doctree):
    """Expose the owning namespace at the established member URLs."""
    domain = app.env.get_domain("py")
    for reference in doctree.findall(addnodes.pending_xref):
        if reference.get("refdomain") == "py" and reference.get("reftarget") == "Key":
            reference["reftarget"] = "bigip_control.adaptor.Key"
    for signature in doctree.findall(addnodes.desc_signature):
        for anchor in tuple(signature["ids"]):
            owner, _, member = anchor.rpartition(".")
            if public := ADAPTOR_REFERENCE_NAMES.get(owner):
                alternate = f"{public}.{member}"
                signature["ids"].append(alternate)
                domain.note_object(alternate, signature.parent["objtype"], alternate,
                                   aliased=True, location=signature)


def resolve_diagram_api_links(app, doctree):
    """Use each page's depth for diagrams shared with the one-level API pages."""
    prefix = "../" * app.env.docname.count("/")
    if prefix != "../":
        for diagram in doctree.findall(graphviz):
            diagram["code"] = diagram["code"].replace('URL="../api/', f'URL="{prefix}api/')


def keep_examples_in_page(app, doctree):
    """Keep marked example sections out of navigation while preserving their links."""
    example_anchors = {
        f"#{anchor}"
        for section in doctree.findall(nodes.section)
        if "inline-example" in section["classes"]
        for anchor in section["ids"]
    }
    if not example_anchors:
        return

    toc = app.env.tocs[app.env.docname]
    for reference in list(toc.findall(nodes.reference)):
        if reference.get("anchorname") in example_anchors:
            entry = reference.parent.parent
            entry.parent.remove(entry)


def setup(app):
    add_type_names()
    app.add_autodocumenter(NativeMethodDocumenter, override=True)
    app.connect("autodoc-process-signature", omit_internal_constructor)
    app.add_css_file("manual-theme.css")
    app.add_css_file("linked-api-examples.css")
    app.add_config_value("bigip_manual_root", os.environ.get("BIGIP_DOCS_SITE", "https://bitwisecook.github.io/bigip-control-rs/"), "env")
    app.connect("config-inited", configure_catalogue_links)
    app.connect("autodoc-process-docstring", format_generated_defaults)
    # Filter after Sphinx collects the navigation tree from the document.
    app.connect("doctree-read", add_adaptor_member_aliases)
    app.connect("doctree-read", resolve_diagram_api_links)
    app.connect("doctree-read", keep_examples_in_page, priority=800)
    app.connect("doctree-resolved", link_published_designs)
    app.connect("env-updated", collect_glossary_definitions)
    app.connect("doctree-resolved", add_glossary_hover)
    app.connect("html-page-context", link_reference_examples)
    app.connect("build-finished", export_glossary_definitions)
    diagrams = runpy.run_path(str(Path(__file__).with_name("diagram_theme.py")))
    app.connect("build-finished", diagrams["theme_sphinx_diagrams"])
