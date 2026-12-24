// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The statistics of a device.

import { frozen } from "../internal.mjs";

/** Catalogue identity, including the full parent identity of a part. */
export interface StatisticObject {
  readonly kind: string;
  readonly name: string | null;
  readonly parent: StatisticObject | null;
}

export type StatisticValue = bigint | string | boolean | readonly StatisticValue[];

export interface StatisticSample {
  readonly object: StatisticObject;
  readonly source: string;
  readonly epoch: string | null;
  readonly time: Date | null;
  readonly values: Readonly<Record<string, StatisticValue>>;
}

/** Device statistics and diagnostics for rows or values that could not be joined or decoded. */
export interface Statistics {
  readonly authority: string;
  readonly samples: readonly StatisticSample[];
  readonly unjoined: readonly {
    readonly kind: string;
    readonly keys: Readonly<Record<string, string>>;
    readonly matches: readonly StatisticObject[];
  }[];
  readonly refused: readonly {
    readonly object: StatisticObject;
    readonly statistic: string;
    readonly text: string;
  }[];
}

type RawStatistic = { readonly integer: string } | string | boolean | readonly RawStatistic[];

interface RawSample extends Omit<StatisticSample, "time" | "values"> {
  readonly time_unix_ns: string | number | null;
  readonly values: Readonly<Record<string, RawStatistic>>;
}

function statisticValue(value: RawStatistic): StatisticValue {
  if (typeof value !== "object") return value;
  return "integer" in value ? BigInt(value.integer) : value.map(statisticValue);
}

/** Decodes the tagged JSON shared by the native and browser statistics bindings. */
export function statisticsFacet(json: string): Statistics {
  const { authority, samples, unjoined, refused } =
    JSON.parse(json) as Omit<Statistics, "samples"> & { readonly samples: readonly RawSample[] };
  return frozen({ authority, unjoined, refused, samples: samples.map(({ time_unix_ns, values, ...sample }) => ({
    ...sample,
    time: time_unix_ns === null ? null : new Date(Number(BigInt(time_unix_ns) / 1_000_000n)),
    values: Object.fromEntries(Object.entries(values).map(([name, value]) => [name, statisticValue(value)])),
  })) });
}
