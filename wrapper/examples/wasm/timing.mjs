// SPDX-License-Identifier: MIT

import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const rule = "/Common/checkout";
const input = document.createElement("input");
input.type = "file";
input.accept = "application/json,.json";
input.setAttribute("aria-label", "Saved rule stats JSON");

const output = document.createElement("pre");
input.addEventListener("change", async () => {
  const [file] = input.files;
  if (!file) return;
  try {
    const timing = client.parseRuleTiming(rule, await file.text());
    output.textContent = timing.events.map(row =>
      [row.event, row.executions, row.minCycles, row.aborts]
        .map(value => value?.toString() ?? "-").join(" "),
    ).join("\n");
  } catch (error) {
    output.textContent = error.message;
  }
});
document.body.append(input, output);
