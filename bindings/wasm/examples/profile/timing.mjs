// SPDX-License-Identifier: MIT

// Show the processor cycles of each event of an iRule, from a file that the user selects.
// The file is a saved answer of iControl REST. There is no connection to a device.

import init, { invoke } from "bigip-control-wasm";
import { RuleTiming, useModule } from "bigip-control-wasm/browser";

// Start the WebAssembly module, and give it to the classes. Do this one time for each page.
await init();
useModule(invoke);

// Make a field to select the file, and a place for the result.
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
    // Give the text of the file to the library. JSON.parse loses digits of large counters.
    const timing = RuleTiming.parse(rule, await file.text());

    // Show one line for each event. The sign "-" means that the answer does not have the counter.
    output.textContent = timing.events.map(row =>
      [row.event, row.executions, row.minCycles, row.aborts]
        .map(value => value?.toString() ?? "-").join(" "),
    ).join("\n");
  } catch (error) {
    // The file is not an answer for this iRule. Show the reason.
    output.textContent = error.message;
  }
});
document.body.append(input, output);
