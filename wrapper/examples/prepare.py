# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Write offline request files for the multi-language examples."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ESTATE = ROOT / "docs/design/f5/examples"
TRACE = Path(__file__).with_name("branch-trace.txt")
BYTECODE = Path(__file__).with_name("opcode-probe.jsonl")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    output = parser.parse_args().output
    output.mkdir(parents=True, exist_ok=True)
    requests = {
        "01-monitor": ("monitor_policy", "min 1 of { /Common/tcp /Common/https }"),
        "02-estate": (
            "estate_preview",
            json.loads((ESTATE / "checkout-estate.json").read_text()),
        ),
        "03-release": (
            "application_plan",
            json.loads((ESTATE / "checkout-two-site-release.json").read_text()),
        ),
        "04-replay": (
            "profile_replay",
            {
                "virtual_path": "/Common/__tcl_lsp_probe_fu21_s1_vs_b",
                "rule": "/Common/__tcl_lsp_probe_fu21_s1_branch",
                "event": "HTTP_REQUEST",
                "records": TRACE.read_text(),
            },
        ),
        "05-disassemble": ("profile_disassemble", BYTECODE.read_text().splitlines()[0]),
        "06-rejected": ("monitor_policy", "min impossible of { /Common/tcp }"),
    }
    for name, (operation, data) in requests.items():
        request = {"version": 1, "operation": operation, "input": data}
        (output / f"{name}.json").write_text(
            json.dumps(request) + "\n", encoding="utf-8"
        )


if __name__ == "__main__":
    main()
