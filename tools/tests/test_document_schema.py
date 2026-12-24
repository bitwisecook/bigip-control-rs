# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""The types that the import tool makes from a small JSON Schema."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
TOOL = ROOT / "tools" / "import-document-schema.py"


def a_class(name, properties, **more):
    return {"type": "object", "properties": {"class": {"const": name}, **properties}, **more}


SCHEMA = {
    "$ref": "#/definitions/Tenant",
    "definitions": {
        "Tenant": {
            "type": "object",
            "properties": {"class": {"const": "Tenant"}},
            "additionalProperties": {
                "properties": {"class": {"enum": ["Pool", "Monitor"]}},
                "allOf": [
                    {
                        "if": {"properties": {"class": {"const": name}}},
                        "then": {"$ref": f"#/definitions/{name}"},
                    }
                    for name in ("Pool", "Monitor")
                ],
            },
        },
        "Pool": a_class(
            "Pool",
            {
                "remark": {"type": "string", "maxLength": 64, "description": "Text of the source"},
                "timeout": {"type": "integer", "minimum": 0, "default": 5, "description": "Time in seconds"},
                "mode": {"enum": ["fast", "slow"]},
                "free": {"anyOf": [{"enum": ["any"]}, {"type": "string"}]},
                "address": {"type": "string", "format": "f5ip"},
                "monitor": {"$ref": "#/definitions/Pointer"},
                "key": {"type": "string", "f5PostProcess": {"tag": "secret"}},
                "ports": {"type": "array", "items": {"type": "integer"}},
                "result": {"type": "string", "readOnly": True},
                "nothing": {},
            },
            required=["class", "address"],
            additionalProperties=False,
        ),
        "Pointer": {
            "type": "object",
            "properties": {
                "bigip": {
                    "type": "string",
                    "f5PostProcess": {"tag": "bigComponent", "data": ["list ltm monitor http"]},
                },
                "use": {
                    "type": "string",
                    "f5PostProcess": {
                        "tag": "pointer",
                        "data": {"properties": {"class": {"const": "Monitor"}}},
                    },
                },
            },
        },
        "Monitor": a_class(
            "Monitor",
            {"sort": {"enum": ["http", "icmp"]}},
            allOf=[
                {
                    "if": {"properties": {"sort": {"const": "http"}}},
                    "then": {"properties": {"send": {"type": "string"}}, "required": ["send"]},
                }
            ],
        ),
        "Unused": a_class("Unused", {}),
    },
}


def run(directory, schema, *more):
    file = directory / "schema.json"
    file.write_text(json.dumps(schema))
    command = [sys.executable, TOOL, file, "--engine", "test", "--version", "1", "--origin", "here", *more]
    return subprocess.run(command, capture_output=True, text=True, check=False)


@pytest.fixture(scope="module")
def made(tmp_path_factory):
    done = run(tmp_path_factory.mktemp("schema"), SCHEMA)
    assert done.returncode == 0, done.stderr
    assert "Pool.nothing" in done.stderr
    return json.loads(done.stdout)


@pytest.mark.parametrize(
    ("name", "shape"),
    [
        ("class", {"type": "word", "words": ["Pool"], "constant": "Pool", "closed": True}),
        ("remark", {"type": "text", "max_length": 64}),
        ("timeout", {"type": "integer", "minimum": 0, "default": 5, "unit": "seconds"}),
        ("mode", {"type": "word", "words": ["fast", "slow"], "closed": True}),
        ("free", {"type": "word", "words": ["any"]}),
        ("address", {"type": "address", "prefix": "optional", "route_domain": True}),
        (
            "monitor",
            {
                "type": "block",
                "link": {"by": ["bigip", "use"], "classes": ["Monitor"], "kinds": ["ltm/monitor/http"]},
            },
        ),
        ("key", {"type": "text", "secret": True}),
        ("ports", {"type": "list", "of": {"type": "integer"}}),
        ("result", {"type": "text", "read_only": True}),
        ("nothing", {"type": "any"}),
    ],
)
def test_property(made, name, shape):
    assert made["classes"]["Pool"]["properties"][name] == shape


def test_structure(made):
    assert made["root"] == {"type": "block", "class": "Tenant"}
    assert made["classes"]["Tenant"]["others"] == {
        "type": "block",
        "by": "class",
        "classes": {"Monitor": "Monitor", "Pool": "Pool"},
    }
    assert set(made["classes"]) == {"Monitor", "Pool", "Tenant"}
    assert made["classes"]["Pool"]["required"] == ["address", "class"]
    assert made["classes"]["Pool"]["closed"] is True


def test_variant_adds_properties(made):
    assert made["classes"]["Monitor"]["variants"] == {
        "by": "sort",
        "of": {"http": {"type": "block", "properties": {"send": {"type": "text"}}, "required": ["send"]}},
    }


def test_text_of_the_source_stays_out(made):
    assert "Text of the source" not in json.dumps(made)


def test_review(tmp_path):
    review = tmp_path / "review.json"
    review.write_text(json.dumps({"properties": {"Pool.nothing": {"type": {"type": "flag"}, "why": "seen"}}}))
    done = run(tmp_path, SCHEMA, "--review", review)
    assert json.loads(done.stdout)["classes"]["Pool"]["properties"]["nothing"] == {"type": "flag"}

    review.write_text(json.dumps({"properties": {"*.absent": {"type": {"type": "flag"}, "why": "seen"}}}))
    assert run(tmp_path, SCHEMA, "--review", review).returncode != 0


def test_open_word_keeps_the_property_without_a_type(tmp_path):
    named = {"properties": {"name": {"const": "one"}}}
    schema = {
        "type": "object",
        "properties": {
            "class": {"const": "Request"},
            "name": {"anyOf": [{"enum": ["one"]}, {"type": "string"}]},
            "parameters": {"type": "object"},
        },
        "allOf": [
            {"if": named, "then": {"properties": {"parameters": {"$ref": "#/definitions/One"}}}},
        ],
        "definitions": {"One": a_class("One", {"port": {"type": "integer"}})},
    }
    made = json.loads(run(tmp_path, schema).stdout)
    request = made["classes"]["test"]
    assert request["properties"]["parameters"] == {"type": "map", "of": {"type": "any"}}
    assert request["variants"]["of"]["one"]["properties"] == {"parameters": {"type": "block", "class": "One"}}
