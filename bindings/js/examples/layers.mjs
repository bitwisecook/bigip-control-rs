// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Answer requests of the binding protocol, without a device. Each argument is a file with one request.
//
// The protocol is for tools that speak JSON. A program uses the classes of the package instead.
//
//     node layers.mjs request.json

import { readFileSync } from "node:fs";
import { respond } from "bigip-control/protocol";

for (const path of process.argv.slice(2)) {
  // Show the answer as one line of JSON. A refusal is also an answer, so there is no error to catch.
  console.log(respond(readFileSync(path, "utf8")));
}
