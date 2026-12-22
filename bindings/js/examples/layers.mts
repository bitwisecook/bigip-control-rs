// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { BindingError, invoke, type EstateInput, type Release, type ReplayInput } from "../index.mjs";

type Request =
  | { operation: "monitor_policy"; input: string }
  | { operation: "estate_preview"; input: EstateInput }
  | { operation: "application_plan"; input: Release }
  | { operation: "profile_replay"; input: ReplayInput }
  | { operation: "profile_disassemble"; input: string };

function dispatch(request: Request) {
  switch (request.operation) {
    case "monitor_policy":
      return invoke(request.operation, request.input);
    case "estate_preview":
      return invoke(request.operation, request.input);
    case "application_plan":
      return invoke(request.operation, request.input);
    case "profile_replay":
      return invoke(request.operation, request.input);
    case "profile_disassemble":
      return invoke(request.operation, request.input);
  }
}

for (const path of process.argv.slice(2)) {
  // The cast is safe only because prepare.py writes these files. Validate JSON from other sources first.
  const request = JSON.parse(readFileSync(path, "utf8")) as Request;
  try {
    console.log(JSON.stringify({ version: 1, result: dispatch(request) }));
  } catch (error) {
    if (!(error instanceof BindingError)) throw error;
    console.log(JSON.stringify({ version: 1, error: error.record ?? { code: error.code, message: error.message } }));
  }
}
