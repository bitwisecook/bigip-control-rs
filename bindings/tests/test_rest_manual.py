# SPDX-License-Identifier: MIT

"""Each route page has an example, and the example program returns the exact response."""

import argparse
from functools import partial
import os
import subprocess
from pathlib import Path
import sys

from test_rest_fixture import COLLECTION, INSTANCE, TokenHandler, VIRTUAL, json_payload, serve_https

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from render_rest_usage import INSPECTION_PROGRAMS, READ_METHODS, VIRTUAL as ROUTE, inspect_arguments, reference_slug  # noqa: E402
from render_tcl_reference import render_rest  # noqa: E402
from binding_catalogue import ROOT, rest_routes, route_methods  # noqa: E402


def verify_pages(language):
    expected = {(method, row["path"]) for row in rest_routes()
                for method in route_methods(row) & READ_METHODS}
    rendered = set()

    def check(path, title, body, _parent, api=None):
        method, _, route = title.partition(" ")
        if method in READ_METHODS:
            runner = " ".join(INSPECTION_PROGRAMS[language][1])
            if f'id="{reference_slug(language)}"' not in body or runner not in body or not api:
                raise ValueError(f"{path} lacks the runnable {language} route example")
            rendered.add((method, route))
        elif f'id="{reference_slug(language)}"' in body:
            raise ValueError(f"{path} unexpectedly exposes an inspection example")

    render_rest(ROOT, check, language)
    if rendered != expected:
        raise ValueError(f"{language} REST example drift: missing {sorted(expected - rendered)[:5]}, extra {sorted(rendered - expected)[:5]}")
    return len(rendered)


def verify_example(command):
    requests = []
    statuses = {
        ("GET", COLLECTION): b"200", ("GET", INSTANCE): b"200",
        ("HEAD", COLLECTION): b"200", ("HEAD", INSTANCE): b"403",
        ("OPTIONS", COLLECTION): b"204", ("OPTIONS", INSTANCE): b"204",
    }
    with serve_https(partial(TokenHandler, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        for (verb, path), status in statuses.items():
            template = ROUTE if path == COLLECTION else f"{ROUTE}/{{resource-id}}"
            args = inspect_arguments(template, verb)
            if path == INSTANCE:
                args[2] = VIRTUAL["fullPath"]
            result = subprocess.run([*command, *args], env=env, capture_output=True, timeout=30, check=True)
            headers, divider, body = result.stdout.partition(b"\n\n")
            first = headers.splitlines()[0] if headers else b""
            if not divider or first.split()[:2] != [b"HTTP", status]:
                raise ValueError(f"{verb} {path}: unexpected HTTP status")
            if verb == "GET":
                expected = {"items": [VIRTUAL]} if path == COLLECTION else VIRTUAL
                if body != json_payload(expected):
                    raise ValueError(f"{verb} {path}: the native body changed")
                if path == COLLECTION and [line for line in headers.splitlines() if line.startswith(b"set-cookie:")] != [
                    b"set-cookie: a=1", b"set-cookie: b=2",
                ]:
                    raise ValueError(f"{verb} {path}: repeated headers were lost")
            elif body:
                raise ValueError(f"{verb} {path}: unexpected body")
        rejected = subprocess.run([*command, "DELETE", ROUTE], env=env, capture_output=True, timeout=30, check=False)
        if rejected.returncode == 0 or rejected.stdout:
            raise ValueError("the example accepted an unsupported method")
    if requests != list(statuses):
        raise ValueError(f"unexpected manual example requests: {requests}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--language", choices=INSPECTION_PROGRAMS, default="Rust")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the manual example command")
    pages = verify_pages(args.language)
    verify_example(command)
    print(f"Checked {pages} {args.language} read-method pages and six HTTPS manual calls")
