// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Answers requests of the binding protocol, without a device. Each argument is a file that has one request.

import { readFileSync } from "node:fs";
import { respond } from "bigip-control/protocol";

for (const path of process.argv.slice(2)) {
  // A refusal is a part of the reply, so there is no error to catch.
  console.log(respond(readFileSync(path, "utf8")));
}
