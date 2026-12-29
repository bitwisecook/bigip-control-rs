// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Answer one request of the binding protocol in a web page. The page connects to no device.

import init, { invoke } from "./dist/bigip_control_wasm.js";

/** Answers a request. It can be a File from the user, a Response of fetch, or JSON text. */
export async function run(request, initOptions) {
  // Start the WebAssembly module. A second call has no effect.
  await init(initOptions);

  // Send the text of the request to the module, and read its answer.
  const input = typeof request === "string" ? request : await request.text();
  return JSON.parse(invoke(input));
}
