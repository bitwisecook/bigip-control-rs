# SPDX-License-Identifier: MIT

"""Examples in one language for the generated manuals."""

from functools import lru_cache
from html import escape
from textwrap import indent

try:
    from pygments import highlight
    from pygments.formatters import HtmlFormatter
    from pygments.lexers import get_lexer_by_name
except ImportError:
    highlight = None

REST_ENV = "Set BIGIP_HOST to the management host, BIGIP_USERNAME to the account and BIGIP_PASSWORD to its password."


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


EXAMPLE_FOLDERS = {"JavaScript": "js", "TypeScript": "js", "C++": "cpp"}


def example_source(root, language, name):
    folder = root / "crates/control" if language == "Rust" else (
        root / "bindings" / EXAMPLE_FOLDERS.get(language, language.lower()))
    return (folder / "examples" / name).read_text(encoding="utf-8")


def tcl_read(body, *, ssh=False):
    kind = "TMSH" if ssh else "IControlRest"
    setup = 'dict set options known_hosts $::env(BIGIP_KNOWN_HOSTS)\n' if ssh else ''
    return (
        'package require bigip::binding 2.0\n\n'
        'set options [dict create host $::env(BIGIP_HOST) \\\n'
        '    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]\n'
        + setup + f'set driver [::bigip::{kind} new $options]\n'
        'set adaptor [::bigip::Adaptor new $driver]\n'
        'try {\n' + indent(body, '    ') +
        '\n} finally {\n    $adaptor destroy\n    $driver destroy\n}\n'
    )


def python_driver(*, ssh=False):
    if ssh:
        return ('TmshDriver(Connection.ssh(os.environ["BIGIP_HOST"], os.environ["BIGIP_USERNAME"], '
                'os.environ["BIGIP_KNOWN_HOSTS"]))')
    return 'RestDriver(Connection.https(os.environ["BIGIP_HOST"], os.environ["BIGIP_USERNAME"]))'
