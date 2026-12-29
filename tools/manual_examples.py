# SPDX-License-Identifier: MIT

"""Examples in one language for the generated manuals."""

from functools import lru_cache
from html import escape
import os
import re
import subprocess

try:
    from pygments import highlight
    from pygments.formatters import HtmlFormatter
    from pygments.lexers import get_lexer_by_name
except ImportError:
    highlight = None

REST_ENV = "Set BIGIP_HOST to the management host, BIGIP_USERNAME to the account and BIGIP_PASSWORD to its password. " \
    "If a private certificate authority signed the certificate of the device, set BIGIP_CA_FILE to its PEM file."


# The CLI emits inline colours. Use class names so both palettes stay legible.
TCL_COLOURS = {
    "#2b6cb0": ("command", "#20558a", "#9acdff"),
    "#2c5282": ("subcommand", "#2c5282", "#a9c8ee"),
    "#6b7280": ("comment", "#525d6e", "#bac6d3"),
    "#9f3ec7": ("variable", "#793097", "#e7b5fa"),
    "#0f766e": ("substitution", "#14665f", "#84e3d5"),
    "#2f855a": ("braced", "#236a47", "#96dda9"),
    "#b7791f": ("expansion", "#845310", "#f7ce8a"),
}

TCL_SPAN = re.compile(r'<span style="color:(#[0-9a-f]{6});(?:font-weight:600;)?">')


def tcl_styles():
    base = ".tcl-code { color-scheme: light dark; background: light-dark(#edf5fc, #172534); }"
    tokens = [
        f".tcl-code .tcl-{name} {{ color: light-dark({light}, {dark}); }}"
        for name, light, dark in TCL_COLOURS.values()
    ]
    return "\n".join((base, *tokens, ".tcl-code .tcl-command { font-weight: 600; }", ""))


@lru_cache(maxsize=256)
def tcl_code(executable, program):
    response = subprocess.run(
        [executable, "highlight", "--format", "html", f"--source={program}"],
        capture_output=True, text=True, check=True, timeout=15,
    )
    if response.stdout == "<pre></pre>\n":
        fragment = ""
    elif response.stdout.startswith("<pre>\n") and response.stdout.endswith("\n</pre>\n"):
        fragment = response.stdout.removeprefix("<pre>\n").removesuffix("\n</pre>\n")
    else:
        raise ValueError("Tcl highlighter returned an unexpected HTML fragment")

    def token(match):
        spec = TCL_COLOURS.get(match[1])
        return f'<span class="tcl-{spec[0]}">' if spec else "<span>"

    fragment = TCL_SPAN.sub(token, fragment)
    if "<" in re.sub(r'<span(?: class="tcl-[a-z]+")?>|</span>', "", fragment):
        raise ValueError("Tcl highlighter returned an unexpected HTML tag")
    return f'<div class="catalogue-code tcl-code"><pre><code>{fragment}</code></pre></div>'


def example_styles():
    if highlight is None:
        return tcl_styles()
    light = HtmlFormatter(style="default").get_style_defs(".catalogue-code")
    dark = HtmlFormatter(style="native").get_style_defs(".catalogue-code")
    return f"{light}\n@media (prefers-color-scheme: dark) {{\n{dark}\n}}\n{tcl_styles()}"


def highlighted_code(language, program):
    if language.lower() == "tcl" and (executable := os.environ.get("BIGIP_DOCS_TCL_HIGHLIGHTER")):
        return tcl_code(executable, program)
    if highlight is None:
        return f"<pre><code>{escape(program)}</code></pre>"
    lexer = get_lexer_by_name(language.lower(), stripnl=False)
    return highlight(program, lexer, HtmlFormatter(cssclass="catalogue-code"))


@lru_cache(maxsize=256)
def example_block(language, program, *, anchor=None):
    anchor = anchor or language.lower()
    return f'<h3 id="{escape(anchor, quote=True)}">{language}</h3>' + highlighted_code(language, program)


def python_example(program, snippet, *, anchor=None):
    """Show an operation excerpt and link it to the complete bundled program."""
    source = f"bindings/python/examples/{program}"
    return (example_block("Python", snippet, anchor=anchor)
            + f'<p><a href="python-example:{escape(source, quote=True)}">Complete Python program</a></p>')


EXAMPLE_FOLDERS = {"JavaScript": "js", "TypeScript": "js", "C++": "cpp"}


def example_source(root, language, name):
    folder = root / "crates/control" if language == "Rust" else (
        root / "bindings" / EXAMPLE_FOLDERS.get(language, language.lower()))
    return (folder / "examples" / name).read_text(encoding="utf-8")
