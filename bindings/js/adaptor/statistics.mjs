// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { frozen } from "../internal.mjs";

function statisticValue(value) {
  if (Array.isArray(value)) return value.map(statisticValue);
  return typeof value === "object" ? BigInt(value.integer) : value;
}

/** Decodes the tagged JSON shared by the native and browser statistics bindings. */
export function statisticsFacet(json) {
  const { authority, samples, unjoined, refused } = JSON.parse(json);
  return frozen({ authority, unjoined, refused, samples: samples.map(({ time_unix_ns, values, ...sample }) => ({
    ...sample,
    time: time_unix_ns === null ? null : new Date(Number(BigInt(time_unix_ns) / 1_000_000n)),
    values: Object.fromEntries(Object.entries(values).map(([name, value]) => [name, statisticValue(value)])),
  })) });
}
