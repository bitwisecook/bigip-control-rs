# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import importlib.util
import json
from pathlib import Path
import subprocess
import tomllib

import pytest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "collect_document_schema", ROOT / "tools/collect-document-schema.py"
)
tool = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(tool)


def when(name, then):
    return {"if": {"properties": {"class": {"const": name}}}, "then": then}


NETWORK = {
    "allOf": [
        when("VLAN", {"$ref": "#/definitions/vlan"}),
        when("SelfIp", {
            "properties": {
                "class": {"const": "SelfIp"},
                "network": {"anyOf": [{"format": "f5ip"}, {"enum": ["default"]}]},
                "address": {"type": "string", "format": "f5ip"},
                "vlan": {"type": "string"},
                "allowService": {
                    "oneOf": [
                        {"type": "string", "enum": ["all"]},
                        {"type": "array", "items": {"type": "string"}},
                    ]
                },
            },
            "required": ["class", "address"],
        }),
        when("User", {
            "if": {"properties": {"kind": {"const": "root"}}},
            "then": {
                "required": ["kind", "old"],
                "properties": {"kind": {"const": "root"}, "old": {"type": "string"}},
            },
            "else": {
                "required": ["kind"],
                "properties": {"kind": {"const": "regular"}, "shell": {
                    "oneOf": [{"enum": ["a", "b"]}, {"pattern": "^%"}]
                }},
            },
        }),
        when("License", {"oneOf": [
            {"required": ["by"], "properties": {"by": {"const": "key"}, "key": {"type": "string"}}},
            {"required": ["by"], "properties": {"by": {"const": "pool"}, "pool": {"type": "string"}}},
        ]}),
        when("Remote", {
            "required": ["source"],
            "properties": {"source": {"enum": ["local", "ldap", "ad"]}, "ldap": {"type": "string"}},
            "allOf": [{
                "if": {"properties": {"source": {"anyOf": [{"const": "ldap"}, {"const": "ad"}]}}},
                "then": {"required": ["ldap"]},
            }],
        }),
        when("Provision", {
            "properties": {"class": {"const": "Provision"}},
            "additionalProperties": {"type": "string", "enum": ["none", "nominal"]},
        }),
    ],
    "definitions": {
        "vlan": {
            "properties": {
                "class": {"const": "VLAN"},
                "tag": {"type": "integer", "minimum": 1, "maximum": 4094, "default": 1},
            },
            "if": {"properties": {"tag": {"const": 1}}},
            "then": {"properties": {"tagged": {"type": "boolean"}}},
        }
    },
}
BASE = {
    "properties": {
        "schemaVersion": {"type": "string", "enum": ["1.2.0", "1.1.0"]},
        "webhook": {"type": "string", "format": "uri"},
        "result": {"type": "object", "readOnly": True, "properties": {"code": {"type": "string"}}},
        "Common": {"properties": {
            "class": {"const": "Tenant"}, "hostname": {"type": "string", "format": "hostname"}
        }},
    }
}


@pytest.fixture
def checkout(tmp_path):
    folder = tmp_path / "src/schema/latest"
    folder.mkdir(parents=True)
    (folder / "base.schema.json").write_text(json.dumps(BASE))
    (folder / "network.schema.json").write_text(json.dumps(NETWORK))
    (folder / "remote.schema.json").write_text(json.dumps(
        {"required": ["class", "declaration"], "properties": {"class": {"const": "DO"}, "declaration": {}}}
    ))
    (tmp_path / "src/lib").mkdir()
    settings = [{"nameless": True, "schemaClass": "Provision"}, {"schemaClass": "VLAN"}]
    (tmp_path / "src/lib/configItems.json").write_text(json.dumps(settings))
    git = ["git", "-C", str(tmp_path), "-c", "user.name=t", "-c", "user.email=t@example.com"]
    subprocess.run([*git, "init", "-q"], check=True)
    subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "x"], check=True)
    return tmp_path


def named(name):
    return {"type": "word", "words": [name], "constant": name, "closed": True}


def reviewed(path="SelfIp.vlan", classes=("VLAN",)):
    return {
        "names": {"partition": "Common"},
        "link": [{"paths": [path], "classes": list(classes)}],
        "units": {"seconds": ["VLAN.tag"]},
        "secrets": {"paths": []},
    }


def test_each_condition_of_a_class_gives_its_properties(checkout):
    result = tool.catalogue(checkout, reviewed())
    assert result["version"] == "1.2.0"
    classes = result["classes"]
    assert classes["VLAN"]["properties"] == {
        "class": named("VLAN"),
        "tag": {"type": "integer", "minimum": 1, "maximum": 4094, "default": 1, "unit": "seconds"},
        "tagged": {"type": "flag"},
    }
    own = classes["SelfIp"]["properties"]
    assert own["address"] == {"type": "address", "prefix": "optional", "route_domain": True}
    assert own["vlan"] == {"type": "text", "link": {"classes": ["VLAN"]}}
    assert own["allowService"] == {
        "type": "choice", "of": [{"type": "list", "of": {"type": "text"}}, {"type": "word", "words": ["all"], "closed": True}]
    }
    assert own["network"]["of"] == [
        {"type": "word", "words": ["default"], "closed": True},
        {"type": "address", "prefix": "optional", "route_domain": True},
    ]
    assert classes["SelfIp"]["required"] == ["address", "class"]
    words = {"type": "word", "words": ["none", "nominal"], "closed": True}
    assert classes["Provision"] == {
        "type": "block", "properties": {"class": named("Provision")}, "others": words,
        "required": ["class"], "single": True,
    }


def test_the_word_of_one_property_selects_the_others(checkout):
    classes = tool.catalogue(checkout, reviewed())["classes"]
    assert classes["User"]["required"] == ["class", "kind"]
    assert list(classes["User"]["properties"]) == ["class", "kind"]
    assert classes["User"]["variants"] == {"by": "kind", "of": {
        "root": {"type": "block", "properties": {"old": {"type": "text"}}, "required": ["old"]},
        "regular": {"type": "block", "properties": {"shell": {"type": "word", "words": ["a", "b"]}}},
    }}
    assert classes["License"]["variants"]["of"]["pool"]["properties"] == {"pool": {"type": "text"}}
    remote = classes["Remote"]
    assert list(remote["properties"]) == ["class", "source", "ldap"]
    needed = [remote["variants"]["of"][word].get("required") for word in ("local", "ldap", "ad")]
    assert needed == [None, ["ldap"], ["ldap"]]


def test_a_reviewed_fact_reaches_the_property_of_a_variant(checkout):
    facts = reviewed() | {"secrets": {"paths": ["User.old"], "names": ["User"]}}
    user = tool.catalogue(checkout, facts)["classes"]["User"]
    assert user["variants"]["of"]["root"]["properties"]["old"] == {"type": "text", "secret": True}
    assert user["secret_name"]


def test_the_root_has_the_tenant_and_the_tenant_has_the_objects(checkout):
    result = tool.catalogue(checkout, reviewed())
    assert [part["class"] for part in result["root"]["of"]] == ["Device", "DO"]
    assert result["classes"]["DO"]["properties"]["declaration"] == {"type": "block", "class": "Device"}
    device = result["classes"]["Device"]["properties"]
    assert device["Common"] == {"type": "block", "class": "Tenant"}
    assert device["webhook"] == {"type": "url"}
    assert device["result"]["read_only"]
    tenant = result["classes"]["Tenant"]
    assert tenant["properties"] == {"class": named("Tenant"), "hostname": {"type": "hostname"}}
    assert tenant["others"]["by"] == "class"
    assert sorted(tenant["others"]["classes"]) == [
        "License", "Provision", "Remote", "SelfIp", "User", "VLAN"
    ]


def test_blocks_with_one_name_must_be_equal(checkout):
    facts = reviewed() | {"block": [{"name": "Both", "paths": ["User", "License"]}]}
    with pytest.raises(SystemExit, match="the blocks of Both differ"):
        tool.catalogue(checkout, facts)


@pytest.mark.parametrize("wrong", [reviewed(path="SelfIp.vlans"), reviewed(classes=["Vlan"])])
def test_a_reviewed_name_that_the_schema_does_not_have_fails(checkout, wrong):
    with pytest.raises(SystemExit, match="the schema has no"):
        tool.catalogue(checkout, wrong)


def test_the_file_of_the_catalogue_has_every_reviewed_fact():
    classes = json.loads(tool.OUTPUT.read_text())["classes"]
    values = {path: shape for name, shape in classes.items() for path, shape in tool.walk(name, shape, classes)}
    named = {block["name"] for block in tomllib.loads(tool.REVIEWED.read_text())["block"]}
    values = {
        path: shape for path, shape in values.items()
        if path.partition(".")[0] not in named and not path.startswith("DO.declaration.")
    }
    facts = tomllib.loads(tool.REVIEWED.read_text())
    linked = {path for link in facts["link"] for path in link["paths"]}
    assert linked == {path for path, shape in values.items() if "link" in shape}
    assert set(facts["secrets"]["paths"]) == {p for p, shape in values.items() if "secret" in shape}
    units = {path: unit for unit, paths in facts["units"].items() for path in paths}
    assert units == {path: shape["unit"] for path, shape in values.items() if "unit" in shape}
