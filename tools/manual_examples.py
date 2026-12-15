# SPDX-License-Identifier: MIT

"""Entrypoints for generated, single-language manual examples."""

from functools import lru_cache
from html import escape
from textwrap import indent

try:
    from pygments import highlight
    from pygments.formatters import HtmlFormatter
    from pygments.lexers import get_lexer_by_name
except ImportError:
    highlight = None

REST_ENV = "Set BIGIP_HOST and BIGIP_USERNAME to the management host and account, and BIGIP_PASSWORD to its password."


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
    """Read an example that ships with a language's wrapper."""
    folder = root / "crates/bigip-control" if language == "Rust" else (
        root / "bindings" / EXAMPLE_FOLDERS.get(language, language.lower()))
    return (folder / "examples" / name).read_text(encoding="utf-8")


def go_program(body, *, connection=False, packages=()):
    imports = ["encoding/json", "log", "os", *packages]
    if connection:
        imports.insert(0, "context")
    imports = "\n".join(f'\t"{item}"' for item in imports)
    return (
        'package main\n\nimport (\n' + imports + '\n\n'
        '\tbigip "github.com/bitwisecook/bigip-control-rs/bindings/go"\n)\n\n'
        + ('func required(key string) string {\n'
           '\tvalue := os.Getenv(key)\n\tif value == "" {\n'
           '\t\tlog.Fatalf("set %s", key)\n\t}\n\treturn value\n}\n\n' if connection else '')
        + 'func main() {\n' + indent(body, '\t')
        + '\n\tif err := json.NewEncoder(os.Stdout).Encode(result); err != nil {\n'
          '\t\tlog.Fatal(err)\n\t}\n}\n'
    )


def go_client(body, *, ssh=False, packages=()):
    known = ', KnownHosts: required("BIGIP_KNOWN_HOSTS")' if ssh else ''
    kind = "SSHDriver" if ssh else "RESTDriver"
    setup = (
        'driver := bigip.ReadDriver{Kind: bigip.' + kind + ', Host: required("BIGIP_HOST"),\n'
        '\tUsername: required("BIGIP_USERNAME"), Password: required("BIGIP_PASSWORD")' + known + '}\n'
        'client := bigip.Client{}\n'
    )
    return go_program(setup + body, connection=True, packages=packages)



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
    options = 'os.environ["BIGIP_HOST"], os.environ["BIGIP_USERNAME"], os.environ["BIGIP_PASSWORD"]'
    if ssh:
        return f'drivers.TMSH(drivers.SSH({options}, known_hosts=os.environ["BIGIP_KNOWN_HOSTS"]))'
    return f'drivers.IControlRest({options})'
