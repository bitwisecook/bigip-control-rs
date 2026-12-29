// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Answer requests of the binding protocol, without a device. Each argument is a file with one request.
//
// The protocol is for tools that speak JSON. A program uses the classes of the package instead.
//
//     node layers.mts request.json

import { readFileSync } from "node:fs";
import { BigipError, type Release } from "bigip-control";
import { invoke, respond, type EstateInput, type ReplayInput } from "bigip-control/protocol";

/** The five operations, each with the type of its input. */
type Request =
  | { operation: "monitor_policy"; input: string }
  | { operation: "estate_preview"; input: EstateInput }
  | { operation: "application_plan"; input: Release }
  | { operation: "profile_replay"; input: ReplayInput }
  | { operation: "profile_disassemble"; input: string };

/** Call the operation. The compiler selects the type of the result from the name of the operation. */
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
  // Read one request. The cast is safe because prepare.py writes these files. Validate JSON from other sources first.
  const text = readFileSync(path, "utf8");
  const request = JSON.parse(text) as Request;

  // Show the result as one line of JSON. A refusal is also an answer, with each field of the error.
  try {
    console.log(JSON.stringify({ version: 1, result: dispatch(request) }));
  } catch (error) {
    if (!(error instanceof BigipError)) throw error;
    console.log(respond(text));
  }
}
