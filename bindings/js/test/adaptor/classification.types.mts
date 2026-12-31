// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { ObjectClassification, ObservedObject } from "bigip-control";
import type { ObservedObject as SyncObservation } from "bigip-control/sync";

export function markerRevision(row: ObservedObject | SyncObservation): bigint | null {
  const classification: ObjectClassification = row.classification;
  return classification.kind === "unknown" ? null : classification.revision;
}

export function markerRecord(row: ObservedObject): string | null {
  const classification: ObjectClassification<string> = row.toJSON().classification;
  return classification.kind === "unknown" ? null : classification.revision;
}
