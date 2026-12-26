# SPDX-License-Identifier: MIT

"""Examples in one language for the generated manuals."""

from functools import lru_cache
from html import escape

try:
    from pygments import highlight
    from pygments.formatters import HtmlFormatter
    from pygments.lexers import get_lexer_by_name
except ImportError:
    highlight = None

REST_ENV = "Set BIGIP_HOST to the management host, BIGIP_USERNAME to the account and BIGIP_PASSWORD to its password. " \
    "If a private certificate authority signed the certificate of the device, set BIGIP_CA_FILE to its PEM file."


def example_styles():
    if highlight is None:
        return ""
    light = HtmlFormatter(style="default").get_style_defs(".catalogue-code")
    dark = HtmlFormatter(style="native").get_style_defs(".catalogue-code")
    return f"{light}\n@media (prefers-color-scheme: dark) {{\n{dark}\n}}\n"


def highlighted_code(language, program):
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
