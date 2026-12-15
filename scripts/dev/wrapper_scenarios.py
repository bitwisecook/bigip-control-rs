# SPDX-License-Identifier: MIT

"""Render language-specific examples from a shared estate scenario."""

import json
from pathlib import Path
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[2]
SCENARIOS = ROOT / "docs/reference/wrapper-scenarios.toml"


def render(out):
    outputs = {}
    for scenario in tomllib.loads(SCENARIOS.read_text(encoding="utf-8")).values():
        topology = ROOT / "docs/design/f5" / scenario["topology"]
        manifest = json.loads(topology.read_text())[scenario.get("manifest_key", "manifest")]
        nodes = dict(scenario["nodes"])
        if not set(manifest["authorities"]) <= nodes.keys():
            raise ValueError(f"{scenario['topology']} has authorities missing from its diagram")
        for example in scenario["examples"].values():
            image = example["image"]
            target = out / image
            target.parent.mkdir(parents=True, exist_ok=True)
            quote = lambda value: json.dumps(value, ensure_ascii=False)
            lines = [
                "digraph rollout {",
                'graph [rankdir=LR, bgcolor="transparent", labelloc="t", fontname="sans-serif"];',
                f"label={quote(example['caption'])};",
                'node [shape=box, style="rounded,filled", fillcolor="#e7f0ff", color="#3c5986", fontname="sans-serif"];',
                'edge [fontname="sans-serif", color="#3c5986"];',
                *(f"{quote(name)} [label={quote(label)}];" for name, label in nodes.items()),
                *(f"{quote(start)} -> {quote(end)} [label={quote(label)}];"
                  for start, end, label in scenario["edges"]),
                "}",
            ]
            subprocess.run(["dot", "-Tsvg", "-o", str(target)], input="\n".join(lines), text=True, check=True)
            outputs[ROOT / image] = target
    return outputs
