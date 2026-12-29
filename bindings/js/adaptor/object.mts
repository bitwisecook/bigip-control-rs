// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The identity and the state of an object of an estate.

import type { JsonValue } from "../model/index.mjs";

/**
 * Key of an object: its authority, its kind in catalogue form, such as `"ltm/pool"`, and its name. It is the same
 * for REST and tmsh, which spell paths differently. The partition is the first folder of the name.
 */
export interface ObjectId {
  authority: string;
  kind: string;
  name: string;
}

/** State of one object. `revision` identifies the observed version. */
export type Observation =
  | { state: "unknown" | "absent" }
  | { state: "versioned_absent"; revision: string }
  | { state: "present"; revision: string; value: JsonValue; restorable: boolean; owner?: string | null };
