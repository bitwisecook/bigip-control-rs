# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
import importlib.util
import json
import sys
import tomllib
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(TOOLS))
spec = importlib.util.spec_from_file_location(
    "collect_types", TOOLS / "collect-types.py"
)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

import tmsh_reference as reference  # noqa: E402

KINDS = {"ltm/thing", "ltm/pool", "net/vlan", "ltm/thing/parts"}
TABLE = {
    "names": {"pool": ["ltm/pool"], "defaults-from": ["@self"]},
    "values": {"vlan name": ["net/vlan"]},
    "modules": {},
    "paths": {"ltm/thing#other": []},
}


def told(text: str) -> dict:
    [(path, option)] = reference.options_of(reference.tokens_of(text)).items()
    return tool.described("ltm/thing", path, option, tool.Links(TABLE, KINDS))


@pytest.mark.parametrize(
    ("text", "facts"),
    [
        ("size [integer]", {"form": "integer"}),
        (
            "mode [fast | slow]",
            {"form": "text", "keywords": ["fast", "slow"], "closed": True},
        ),
        ("port [[service] | none]", {"form": "text"}),
        (
            "limit [[integer] | indefinite]",
            {"form": "integer", "keywords": ["indefinite"]},
        ),
        ("pool [[name] | none]", {"form": "link", "to": ["ltm/pool"]}),
        ("defaults-from [name]", {"form": "link", "to": ["ltm/thing"]}),
        ("other [vlan name]", {"form": "text"}),
        (
            "on [add | delete] { [vlan name] ... }",
            {"form": "links", "to": ["net/vlan"]},
        ),
        (
            "sources [add | delete] { [ip address] ... }",
            {"form": "list", "items": "address"},
        ),
        ("inner { size [integer] }", {"form": "block"}),
    ],
)
def test_the_reference_gives_the_form(text: str, facts: dict) -> None:
    assert told(text) == facts


def test_a_word_of_the_lab_opens_a_set() -> None:
    page = {"form": "text", "keywords": ["fast", "slow"], "closed": True}
    lab = {"form": "text"}
    assert tool.joined(lab, page, {"fast"}, set())["closed"]
    assert "closed" not in tool.joined(lab, page, {"medium"}, set())
    assert tool.joined(lab, page, {"FAST"}, set())["keywords"] == ["slow", "FAST"]


def test_the_lab_decides_the_structure_and_the_shape() -> None:
    assert tool.joined({"form": "block"}, {"form": "text"}, set(), set()) == {
        "form": "block"
    }
    lab = {"form": "text"}
    address = {"form": "address"}
    assert tool.joined(lab, address, set(), {"address"}) == address
    assert tool.joined(lab, address, set(), {"word"}) == lab


def test_a_fact_of_the_catalogue_stays() -> None:
    page = {"form": "text", "keywords": ["fast", "slow"], "closed": True}
    assert tool.changed("ltm/thing#size", {"form": "integer"}, page) == {}
    assert "closed" not in tool.changed(
        "ltm/thing#size", {"form": "text", "default": "medium"}, page
    )
    assert tool.changed(
        "ltm/thing#size", {"form": "text", "default": "fast"}, page
    ) == {
        "keywords": ["fast", "slow"],
        "closed": True,
    }


def test_a_link_to_a_kind_that_does_not_exist_stops_the_tool() -> None:
    table = TABLE | {"names": {"pool": ["ltm/pond"]}}
    [option] = reference.options_of(reference.tokens_of("pool [name]")).values()
    with pytest.raises(SystemExit, match="ltm/pond"):
        tool.Links(table, KINDS).of("ltm/thing", "pool", option)


def test_the_tool_writes_a_pack(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    lab = {
        "ltm/thing": {
            "rest-list": {
                "properties": {
                    "size": {"count": 1, "types": ["int"], "words": []},
                    "inner": {"count": 1, "types": ["dict"], "words": []},
                    "inner.depth": {"count": 1, "types": ["int"], "words": []},
                }
            }
        }
    }
    (tmp_path / "lab.json").write_text(json.dumps({"kinds": lab}))
    (tmp_path / "bigip.catalogue").write_text("model\tkind\tltm/thing\n")
    monkeypatch.setattr(tool, "OUTPUT", tmp_path / "types")
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "x",
            "--lab",
            str(tmp_path / "lab.json"),
            "--catalogue",
            str(tmp_path / "bigip.catalogue"),
        ],
    )
    tool.main()
    pack = tomllib.loads((tmp_path / "types" / "ltm.toml").read_text())
    facts = {(r["part"], r["id"]): r["facts"] for r in pack["record"]}
    assert facts["model", "ltm/thing#size"] == {"form": "integer", "unstated": "unread"}
    assert facts["model", "ltm/thing#inner"] == {"form": "block"}
    assert facts["rest", "ltm/thing#inner/depth"] == {"name": "depth"}


def test_a_new_field_of_a_reviewed_kind_permits_no_write(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    number = {"count": 1, "types": ["int"], "words": []}
    fields = dict.fromkeys(("size", "newSize", "pool"), number)
    lab = {"ltm/thing": {"rest-list": {"properties": fields}}}
    (tmp_path / "lab.json").write_text(json.dumps({"kinds": lab}))
    (tmp_path / "bigip.catalogue").write_text(
        "model\tkind\tltm/thing\treviewed=true\n"
        "model\tfield\tltm/thing#size\tform=integer\treviewed=true\n"
        "model\tfield\tltm/thing#default-pool\tform=link\treviewed=true\n"
        "rest\tfield\tltm/thing#default-pool\tname=pool\n"
    )
    monkeypatch.setattr(tool, "OUTPUT", tmp_path / "types")
    arguments = ["--lab", "lab.json", "--catalogue", "bigip.catalogue"]
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(sys, "argv", ["x", *arguments])
    tool.main()
    pack = tomllib.loads((tmp_path / "types" / "ltm.toml").read_text())
    facts = {r["id"]: r["facts"] for r in pack["record"] if r["part"] == "model"}
    assert facts["ltm/thing#new-size"]["unproven-write"] == "true"
    assert "unproven-write" not in facts.get("ltm/thing#size", {})
    assert "ltm/thing#pool" not in facts, "the model calls it default-pool"


def test_an_example_object_gives_types_and_defaults() -> None:
    example = {
        "size": 5,
        "mode": "fast",
        "note": "",
        "secret": None,
        "inner": {"depth": 2},
        "parts": {"isSubcollection": True},
    }
    lab: dict = {}
    defaults = tool.add_examples(lab, {"ltm/thing": {"example": example}})
    seen, rests, _ = tool.lab_facts(lab, KINDS, {})
    assert seen["ltm/thing#size"] == {"form": "integer"}
    assert seen["ltm/thing#inner/depth"] == {"form": "integer"}
    assert seen["ltm/thing#parts"] == {"form": "parts", "to": ["ltm/thing/parts"]}
    assert "ltm/thing#secret" not in seen
    assert defaults["ltm/thing", "mode"] == "fast"


def test_a_default_that_text_leaves_out() -> None:
    text = {"form": "text"}
    assert tool.with_default(text, "") == text
    assert tool.with_default(text, "fast") == text | {"default": "fast"}
    assert tool.with_default(text, "1970-01-01T00:00:00Z") == text | {
        "unstated": "unread"
    }
    closed = {"form": "text", "keywords": ["fast", "slow"], "closed": True}
    assert tool.with_default(closed, "medium") == closed | {"unstated": "unread"}


def test_a_word_beside_a_number_is_a_keyword() -> None:
    facts = tool.joined(
        {"form": "text"}, {"form": "integer"}, {"indefinite", "5"}, {"word"}
    )
    assert facts == {"form": "integer", "keywords": ["indefinite"]}


def test_a_facts_file_states_a_default(tmp_path: Path) -> None:
    path = tmp_path / "facts.tsv"
    path.write_text(
        "property\tform\tkinds or words\n"
        "ltm/thing#mode\tclosed\tfast slow\n"
        "ltm/thing#mode\tdefault\tslow\n"
    )
    assert tool.stated_facts(path, {"ltm/thing"}) == {
        "ltm/thing#mode": {
            "keywords": ["fast", "slow"],
            "closed": True,
            "default": "slow",
        }
    }


def test_a_list_with_members_is_a_block_with_typed_names() -> None:
    links = {"form": "links", "to": ["ltm/pool"]}
    assert tool.as_block(links) == (
        {"form": "blocks", "key": "name"},
        {"form": "link", "to": ["ltm/pool"]},
    )
    networks = {"form": "list", "items": "network"}
    assert tool.as_block(networks)[1] == {"form": "network"}
    assert tool.as_block({"form": "text"}) == ({"form": "block"}, {})


def test_a_facts_file_marks_a_property(tmp_path: Path) -> None:
    path = tmp_path / "facts.tsv"
    path.write_text(
        "property\tform\tkinds or words\n"
        "ltm/thing#0rtt\trest\tdata_0rtt\n"
        "ltm/thing#state\treviewed\t\n"
        "ltm/thing#state\tdevice\t\n"
    )
    assert tool.stated_facts(path, {"ltm/thing"}) == {
        "ltm/thing#0rtt": {"rest": "data_0rtt"},
        "ltm/thing#state": {"reviewed": True, "device": True},
    }


def test_the_words_of_a_page_go_to_a_list() -> None:
    page = {"form": "text", "keywords": ["none", "all", "event"], "closed": True}
    closed = {"form": "list", "keywords": ["all", "event"], "closed": True}
    assert tool.joined({"form": "list"}, page, set(), set()) == closed
    assert "closed" not in tool.joined({"form": "list"}, page, set(), {"text"})


def test_a_link_can_have_the_word_all() -> None:
    link = {"form": "link", "to": ["auth/partition"]}
    facts = tool.joined({"form": "text"}, link, {"all"}, {"all"})
    assert facts == link | {"keywords": ["all"]}


def test_a_block_with_members_stays_a_block_beside_a_kind(tmp_path: Path) -> None:
    page = tmp_path / "security" / "security_profile"
    page.mkdir(parents=True)
    syntax = "MODIFY\n  modify profile [name]\n    urls [add | delete] {\n      [name] {\n        priority [integer]\n      }\n    }"
    page.joinpath("index.json").write_text(json.dumps({"tmsh": {"syntax": syntax}}))
    links = tool.Links(TABLE, {"security/profile", "security/profile/urls"})
    assert "security/profile/urls#priority" in tool.reference_facts(tmp_path, links)
    found = tool.reference_facts(tmp_path, links, {"security/profile#urls"})
    assert found["security/profile#urls/priority"]["form"] == "integer"


def test_the_word_any_can_stand_beside_a_number() -> None:
    page = {"form": "integer", "keywords": ["any"]}
    assert tool.joined({"form": "text"}, page, {"any"}, {"any"}) == page


def test_an_underscore_of_a_page_is_a_hyphen_or_a_placeholder(tmp_path: Path) -> None:
    page = tmp_path / "ltm" / "ltm_thing"
    page.mkdir(parents=True)
    syntax = "MODIFY\n  modify thing [name]\n    high_mark [integer]\n    action_spec\n"
    page.joinpath("index.json").write_text(json.dumps({"tmsh": {"syntax": syntax}}))
    found = tool.reference_facts(tmp_path, tool.Links(TABLE, KINDS))
    assert found == {"ltm/thing#high-mark": {"form": "integer"}}


def test_an_array_of_the_rest_tables_takes_the_form_of_its_entries() -> None:
    known = {"form": "structure", "order": "01019"}
    parts = {"form": "parts", "to": ["net/vlan/interfaces"]}
    assert tool.changed("net/vlan#interfaces", known, parts) == parts
    assert tool.changed("ltm/policy#rules", known, parts) == {}
    assert tool.changed("net/vlan#interfaces", known, {"form": "text"}) == {}


def test_a_word_with_a_space_needs_a_row(tmp_path: Path) -> None:
    table = tmp_path / "type-facts.tsv"
    table.write_text('property\tform\twords\nltm/thing#mode\topen\tfast "very slow"\n')
    stated = tool.stated_facts(table, KINDS)["ltm/thing#mode"]
    facts = {"form": "text", "keywords": ["fast", "very slow"]}
    assert stated["keywords"] == facts["keywords"]
    tool.check_words("ltm/thing#mode", facts, stated)
    with pytest.raises(SystemExit, match="'very slow' has a space"):
        tool.check_words("ltm/thing#mode", facts, {})


def test_a_mention_is_a_link_that_does_not_hold_its_object(tmp_path: Path) -> None:
    table = tmp_path / "type-facts.tsv"
    table.write_text("property\tform\twords\nltm/thing#made-by\tmention\tltm/pool\n")
    assert tool.stated_facts(table, KINDS)["ltm/thing#made-by"] == {
        "form": "link",
        "to": ["ltm/pool"],
        "mention": "true",
    }


def test_a_date_with_a_time_is_a_point_in_time() -> None:
    assert tool.shape_facts({"date-time", "none"}, set()) == {"form": "time"}
    assert tool.shape_facts({"date-time", "text"}, set()) == {}


def test_a_word_beside_an_address_can_be_the_default() -> None:
    facts = {"form": "address", "keywords": ["any6"]}
    assert tool.with_default(facts, "any6")["default"] == "any6"
    assert tool.with_default(facts, "192.0.2.1")["unstated"] == "unread"


def test_a_row_of_the_facts_file_wins_over_the_rest_tables(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "lab.json").write_text('{"kinds": {}}')
    (tmp_path / "bigip.catalogue").write_text(
        "model\tkind\tltm/thing\n"
        "model\tfield\tltm/thing#mode\tdefault=slow\tform=text\n"
        "model\tfield\tltm/thing#state\tdefault=unknown\tform=text\n"
    )
    (tmp_path / "type-facts.tsv").write_text(
        "property\tform\tkinds or words\n"
        "ltm/thing#mode\tdefault\tfast\n"
        "ltm/thing#state\tdevice\t\n"
    )
    (tmp_path / "type-links.toml").write_text("")
    monkeypatch.setattr(tool, "__file__", str(tmp_path / "collect-types.py"))
    monkeypatch.setattr(tool, "OUTPUT", tmp_path / "types")
    monkeypatch.setattr(tool, "reference_facts", lambda *_: {})
    monkeypatch.chdir(tmp_path)
    arguments = ["--lab", "lab.json", "--catalogue", "bigip.catalogue"]
    monkeypatch.setattr(sys, "argv", ["x", *arguments, "--reference", "pages"])
    tool.main()
    pack = tomllib.loads((tmp_path / "types" / "ltm.toml").read_text())
    facts = {r["id"]: r["facts"] for r in pack["record"] if r["part"] == "model"}
    assert facts["ltm/thing#mode"] == {"default": "fast"}
    # The device makes it, so text without it says nothing about its value.
    assert facts["ltm/thing#state"] == {"device": "true", "unstated": "unread"}
