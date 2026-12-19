# SPDX-License-Identifier: MIT

"""Examples in one language for the generated manuals."""

import re
import subprocess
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
GO_LAYERS = ("adaptor", "driver/rest", "model", "transport")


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


@lru_cache(maxsize=1024)
def gofmt(program):
    """The Go program in the form of gofmt, which indents it."""
    try:
        done = subprocess.run(["gofmt"], input=program, capture_output=True, text=True, check=False)
    except FileNotFoundError as error:
        raise SystemExit("gofmt is not installed: the Go examples of the manuals need it") from error
    if done.returncode:
        raise ValueError(f"gofmt refused a Go example: {done.stderr.strip()}\n{program}")
    return done.stdout


def go_program(body, *, connection=False, packages=()):
    imports = ["encoding/json", "log", "os", *packages]
    if connection:
        imports.insert(0, "context")
    imports = "\n".join(f'"{item}"' for item in imports)
    # Import the package of each layer that the body uses.
    layers = "".join(f'"github.com/bitwisecook/bigip-control-rs/bindings/go/{layer}"\n'
                     for layer in GO_LAYERS if re.search(rf"\b{layer.rpartition('/')[2]}\.", body))
    return gofmt(
        'package main\n\nimport (\n' + imports + '\n\n'
        'bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"\n' + layers + ')\n\n'
        + ('func required(key string) string {\n'
           'value := os.Getenv(key)\nif value == "" {\n'
           'log.Fatalf("set %s", key)\n}\nreturn value\n}\n\n' if connection else '')
        + 'func main() {\n' + body
        + '\nif err := json.NewEncoder(os.Stdout).Encode(result); err != nil {\n'
          'log.Fatal(err)\n}\n}\n'
    )


def go_client(body, *, ssh=False, packages=()):
    known = ', KnownHosts: required("BIGIP_KNOWN_HOSTS")' if ssh else ''
    kind = "SSHDriver" if ssh else "RESTDriver"
    setup = (
        'driver := transport.ReadDriver{Kind: transport.' + kind + ', Host: required("BIGIP_HOST"),\n'
        'Username: required("BIGIP_USERNAME"), Password: required("BIGIP_PASSWORD")' + known + '}\n'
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
        return f'transport.TMSH(transport.SSH({options}, known_hosts=os.environ["BIGIP_KNOWN_HOSTS"]))'
    return f'transport.IControlRest({options})'
