# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import tmsh_reference as reference


def read(body: str) -> dict[str, reference.Option]:
    syntax = f"MODIFY\n  modify thing [name]\n    options:\n{body}\nDISPLAY\n  list thing\n    options:\n      one-line [on]\n"
    return reference.options_of(
        reference.tokens_of(reference.closed_blocks(reference.body_of(syntax)))
    )


def test_words_and_values_are_apart() -> None:
    found = read(
        "      mode [fast | slow]\n      port [[service] | none]\n      size [integer]"
    )
    assert found["mode"].words == ["fast", "slow"] and found["mode"].values == []
    assert found["port"].words == ["none"] and found["port"].values == ["service"]
    assert found["size"].values == ["integer"]
    assert "one-line" not in found


def test_a_list_of_values_and_a_list_of_blocks() -> None:
    found = read(
        "      vlans [none | add | delete | replace-all-with] { [vlan name] ... }\n"
        "      rules [add | delete | modify] {\n        [name] {\n          options:\n"
        "            action [allow | drop]\n            source {\n              port [integer]\n"
        "            }\n        }\n      }"
    )
    assert found["vlans"].is_list and found["vlans"].values == ["vlan name"]
    assert found["vlans"].words == []
    assert found["rules"].is_list
    assert found["rules"].members["action"].words == ["allow", "drop"]
    assert found["rules"].members["source"].members["port"].values == ["integer"]


def test_a_block_that_the_page_leaves_open_ends_at_its_indent() -> None:
    found = read("      first {\n        body [string]\n      second [yes | no]")
    assert list(found) == ["first", "second"]
    assert list(found["first"].members) == ["body"]


def test_words_without_a_bar_between_them_are_not_words() -> None:
    found = read("      action [one | two three | four]")
    assert found["action"].words == ["one", "four"]
    assert found["action"].values == ["two three"]


def test_the_folder_of_a_page_names_the_kind(tmp_path: Path) -> None:
    page = tmp_path / "ltm" / "ltm_profile_client-ssl"
    page.mkdir(parents=True)
    syntax = "MODIFY\n  modify client-ssl [name]\n    mode [enabled | disabled]"
    page.joinpath("index.json").write_text(
        json.dumps({"source_url": "https://example.com/", "tmsh": {"syntax": syntax}})
    )
    [(kind, address, options)] = reference.pages(tmp_path)
    assert (kind, address) == ("ltm/profile/client-ssl", "https://example.com/")
    assert options["mode"].words == ["enabled", "disabled"]


def test_an_option_can_have_the_name_of_a_command() -> None:
    syntax = """modify thing [name]
    match {
        community {
            list [string]
        }
        metric [integer]
    }
list thing"""
    match = reference.options_of(reference.tokens_of(reference.body_of(syntax)))[
        "match"
    ]
    assert list(match.members) == ["community", "metric"]
    assert list(match.members["community"].members) == ["list"]


def test_a_list_that_the_page_leaves_open_ends_at_the_next_option() -> None:
    syntax = """vector {
    types [add | delete | replace-all-with] {
        [ack |
         syn]
    types none
    rate [integer]
}
}"""
    vector = reference.options_of(reference.tokens_of(reference.closed_lists(syntax)))[
        "vector"
    ]
    assert list(vector.members) == ["types", "rate"]
    assert vector.members["types"].words == ["ack", "syn"]


def test_a_report_has_the_options_of_each_of_its_commands(tmp_path: Path) -> None:
    page = tmp_path / "analytics" / "analytics_dns_report"
    page.mkdir(parents=True)
    order = "order-by {\n  {\n    measure [measure name]\n    sort-type [asc / desc]\n  } ...\n}"
    syntax = (
        f"DISPLAY\n show report view-by [client-ip | domain-name]\n options:\n{order}\n"
        "SAVE\n save report view-by [client-ip | domain-name]\n options:\n format [csv | pdf]"
    )
    page.joinpath("index.json").write_text(json.dumps({"tmsh": {"syntax": syntax}}))
    [(kind, _, found)] = reference.pages(tmp_path)
    assert kind == "analytics/dns/report"
    assert found["view-by"].words == ["client-ip", "domain-name"]
    assert found["order-by"].is_list
    assert found["order-by"].members["sort-type"].words == ["asc", "desc"]
    assert found["format"].words == ["csv", "pdf"]


def test_a_list_without_its_last_brace_ends_at_the_next_option_of_its_owner():
    syntax = """
         subnet-masks [none | add | delete | modify |
           replace-all-with] {
           name [string] {
              options:
                subnet [IPv4/IPv6 address]
           }
         urls-for-stat-collection [add | delete]
         }
"""
    text = reference.closed_lists(syntax)
    lines = text.splitlines()
    owner = next(i for i, line in enumerate(lines) if "urls-for" in line)
    assert lines[owner - 1] == "}"


def test_an_option_before_the_first_entry_does_not_end_the_list():
    syntax = """
        headers [add | delete | modify | | replace-all-with] {
        location-specific [true | false]
        [name] {
            hname [[URL] | none]
            }
        }
"""
    assert reference.closed_lists(syntax) == "\n".join(syntax.splitlines())
