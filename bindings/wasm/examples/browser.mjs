// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import init, { invoke } from "./dist/bigip_control_wasm.js";

// The request can be a browser File, a Response or UTF-8 JSON text.
export async function run(request, initOptions) {
  await init(initOptions);
  const input = typeof request === "string" ? request : await request.text();
  return JSON.parse(invoke(input));
}
