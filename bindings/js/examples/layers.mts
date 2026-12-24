// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { BigipError, type Release } from "bigip-control";
import { invoke, respond, type EstateInput, type ReplayInput } from "bigip-control/protocol";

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
  const text = readFileSync(path, "utf8");
  const request = JSON.parse(text) as Request;
  try {
    console.log(JSON.stringify({ version: 1, result: dispatch(request) }));
  } catch (error) {
    if (!(error instanceof BigipError)) throw error;
    // The reply on the wire has the refusal with each of its fields.
    console.log(respond(text));
  }
}
