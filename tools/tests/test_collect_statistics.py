# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
import importlib.util
import tomllib
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "collect_statistics", TOOLS / "collect-statistics.py"
)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)


def seen(**types: str) -> dict:
    return {"rest-show": {"properties": {k: {"types": [t]} for k, t in types.items()}}}


def records(kinds: dict, known: set[str] = frozenset()) -> dict:
    found = tomllib.loads(tool.pack(kinds, known)).get("record", [])
    return {one["id"]: one["facts"] for one in found}


def test_a_kind_gives_its_rows_and_a_sort_for_each_value():
    row = seen(
        tmName="str", typeId="str", vsName="str", maxConns="int", cacheSize="str"
    )
    assert records({"ltm/profile/http": row}) == {
        "ltm/profile/http": {
            "rest.route": "/mgmt/tm/ltm/profile/http/stats",
            "rest.keys": "tmName=name",
        },
        "ltm/profile/http#cache-size": {"sort": "text", "rest": "cacheSize"},
        "ltm/profile/http#max-conns": {"sort": "number", "rest": "maxConns"},
        "ltm/profile/http#vs-name": {"sort": "key", "rest": "vsName"},
    }


@pytest.mark.parametrize(
    ("kind", "row"),
    [
        ("ltm/pool", {"tmName": "str", "count": "int"}),
        ("net/self", {"tmName": "str", "count": "int"}),
        ("sys/clock", {"count": "int"}),
        ("ltm/profile/statistics", {"tmName": "str", "typeId": "str"}),
    ],
    ids=["described", "other", "unnamed", "empty"],
)
def test_a_kind_without_rows_of_its_own_stays_out(kind, row):
    assert records({kind: seen(**row)}, {"ltm/pool"}) == {}


def test_a_name_that_says_bits_gives_the_unit():
    assert records({"net/vlan": seen(tmName="str", **{"counters.bitsIn": "int"})})[
        "net/vlan#counters.bits-in"
    ] == {"sort": "number", "unit": "bits", "rest": "counters.bitsIn"}


def test_the_pack_of_the_repository_has_each_statistic_once():
    text = tool.OUTPUT.read_text()
    ids = [(one["record"], one["id"]) for one in tomllib.loads(text)["record"]]
    assert len(ids) == len(set(ids))
    assert not {id for _, id in ids} & tool.described(tool.CATALOGUE)
