// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { BindingError, invoke } from "../index.mjs";

for (const path of process.argv.slice(2)) {
  const { operation, input } = JSON.parse(readFileSync(path, "utf8"));
  try {
    console.log(JSON.stringify({ version: 1, result: invoke(operation, input) }));
  } catch (error) {
    if (!(error instanceof BindingError)) throw error;
    console.log(JSON.stringify({ version: 1, error: error.record ?? { code: error.code, message: error.message } }));
  }
}
