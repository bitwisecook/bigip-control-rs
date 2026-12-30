// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { rangeError } from "../adaptor/errors.mjs";
import type { DeviceIdentity } from "../profile/profile.mjs";

/** A fixed BIG-IP round-robin database (RRD). */
export type RrdDataset = "cpu" | "memory" | "throughput" | "connections";

export const rrdDatasets: readonly RrdDataset[] = ["cpu", "memory", "throughput", "connections"];

/** One bounded AVERAGE history window. */
export interface RrdQuery {
  readonly dataset: RrdDataset;
  /** Exclusive lower timestamp, at whole-second precision. */
  readonly start: Date;
  /** Inclusive upper timestamp, at whole-second precision. */
  readonly end: Date;
  /** Requested archive resolution, in seconds. */
  readonly resolutionSeconds: number;
}

export interface RrdRow {
  /** End of the consolidated interval. */
  readonly time: Date;
  /** Values in column order. Null marks an unknown value. */
  readonly values: readonly [number | null, number | null];
}

/** Owned rows for the selected dataset and observed archive cadence. */
export interface RrdHistory {
  readonly query: RrdQuery;
  readonly columns: readonly [string, string];
  readonly observedStepSeconds: number | null;
  readonly rows: readonly RrdRow[];
}

/** Owned history from one verified member and software build. */
export interface RrdSample extends RrdHistory {
  readonly device: Readonly<DeviceIdentity>;
  readonly readStartedAt: Date;
}

export type RawRrdQuery = readonly [dataset: number, start: number, end: number, resolution: number];
export type RawRrdHistory = readonly [
  member: string, version: string, build: string, readStartedAt: bigint, first: string, second: string,
  step: bigint | null, rows: readonly (readonly [bigint, number | null, number | null])[],
];

export function rrdSelection(query: RrdQuery): RawRrdQuery {
  const dataset = rrdDatasets.indexOf(query.dataset);
  const start = query.start instanceof Date ? query.start.getTime() / 1000 : NaN;
  const end = query.end instanceof Date ? query.end.getTime() / 1000 : NaN;
  const resolution = query.resolutionSeconds;
  if (dataset < 0) throw rangeError("unknown RRD dataset");
  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start <= 0 || end <= start) {
    throw rangeError("RRD history requires an increasing absolute window at whole-second precision");
  }
  if (!Number.isInteger(resolution) || resolution <= 0 || resolution > 0xffffffff) {
    throw rangeError("RRD history resolution must be a positive unsigned 32-bit integer");
  }
  return [dataset, start, end, resolution];
}

export function rrdQueryOf(selection: RawRrdQuery): RrdQuery {
  const [dataset, start, end, resolutionSeconds] = selection;
  return Object.freeze({
    dataset: rrdDatasets[dataset]!, start: new Date(start * 1000), end: new Date(end * 1000), resolutionSeconds,
  });
}

export function rrdSampleOf(selection: RawRrdQuery, history: RawRrdHistory): RrdSample {
  const [member, version, build, readStartedAt, first, second, step, rows] = history;
  return Object.freeze({
    device: Object.freeze({ member, version, build }),
    query: rrdQueryOf(selection),
    readStartedAt: new Date(Number(readStartedAt)),
    columns: Object.freeze([first, second] as const),
    observedStepSeconds: step === null ? null : Number(step),
    rows: Object.freeze(rows.map(([time, a, b]) => Object.freeze({
      time: new Date(Number(time) * 1000),
      values: Object.freeze([a, b] as const),
    }))),
  });
}
