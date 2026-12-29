// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { offline } from "./adaptor/call.mjs";
import { argumentError, localError } from "./adaptor/errors.mjs";
import { rrdQueryOf, rrdSelection } from "./driver/rrd.mjs";
import type { RrdHistory, RrdQuery, RrdSample } from "./driver/rrd.mjs";
import type { DeviceIdentity } from "./profile/profile.mjs";

type Values = readonly [number | null, number | null];

const columns = [
  ["Rratio", "Ridle"], ["Rtmmmemory", "Rtmmused"],
  ["tput_bytes_in", "tput_bytes_out"], ["curclientconns", "curserverconns"],
] as const;

interface SavedHistory {
  columns: readonly [string, string];
  observed_step_seconds: number | null;
  rows: readonly { unix_seconds: number; values: Values }[];
}

/** The caller's trusted host runs a bounded SDK history read for the requested appliance. */
export type HostedRrdReader = (
  query: RrdQuery, device: Readonly<DeviceIdentity>, signal?: AbortSignal,
) => Promise<RrdSample>;

/** Decode saved rrdtool AVERAGE output locally, using the initialized Wasm module. */
export function decodeRrdHistory(query: RrdQuery, output: string): RrdHistory {
  if (typeof output !== "string") throw argumentError("expected saved RRD fetch output");
  // Bound the text before constructing the JSON envelope. Rust also checks the UTF-8 byte budget.
  if (output.length > 32 * 1024) throw localError("exhausted", "bigip.rrd.budget", "RRD output exceeds the response budget");
  const selection = rrdSelection(query);
  const window = rrdQueryOf(selection);
  const [, start, end, resolution] = selection;
  const history = offline<SavedHistory>("rrd_history_decode", {
    query: { dataset: window.dataset, start, end, resolution }, output,
  });
  return Object.freeze({
    query: window,
    columns: Object.freeze(history.columns),
    observedStepSeconds: cadenceOf(history.observed_step_seconds),
    rows: Object.freeze(history.rows.map(row => Object.freeze({
      time: new Date(row.unix_seconds * 1000),
      values: Object.freeze(row.values),
    }))),
  });
}

function badHistory(message: string) {
  return localError("integrity", "bigip.rrd.reply", message);
}

function cadenceOf(step: number | null): number | null {
  if (step !== null && (!Number.isSafeInteger(step) || step <= 0)) throw badHistory("invalid RRD cadence");
  return step;
}

/**
 * Read history through a caller-supplied trusted native host. The helper
 * supplies a typed window, expected appliance and cancellation signal.
 * The host authenticates the appliance and runs the native SDK history read.
 * This module makes no requests of its own.
 */
export async function readHostedRrdHistory(
  query: RrdQuery, expected: Readonly<DeviceIdentity>, read: HostedRrdReader, signal?: AbortSignal,
): Promise<RrdSample> {
  const selection = rrdSelection(query);
  const [dataset, start, end, resolution] = selection;
  if (Math.ceil((end - start) / resolution) > 512) throw argumentError("RRD history exceeds the requested row budget");

  const { member, version, build } = expected;
  if ([member, version, build].some(part => typeof part !== "string" || !part.trim())) {
    throw argumentError("expected a physical RRD member and running build");
  }
  signal?.throwIfAborted();
  const target = Object.freeze({ member, version, build });
  let cancel: (() => void) | undefined;
  const aborted = new Promise<never>((_, reject) => {
    if (signal) {
      cancel = () => reject(signal.reason);
      signal.addEventListener("abort", cancel, { once: true });
    }
  });
  const result = await Promise.race([
    aborted, Promise.resolve().then(() => {
      signal?.throwIfAborted();
      return read(rrdQueryOf(selection), target, signal);
    }),
  ]).finally(() => {
    if (cancel) signal?.removeEventListener("abort", cancel);
  });
  signal?.throwIfAborted();
  if (result.device.member !== member || result.device.version !== version || result.device.build !== build) {
    throw localError("integrity", "bigip.device.identity-changed", "RRD host returned a different member or build");
  }
  if (rrdSelection(result.query).some((value, i) => value !== selection[i])) {
    throw badHistory("RRD host returned a different window");
  }
  const collected = result.readStartedAt.getTime();
  if (!Number.isFinite(collected) || collected <= 0 || !result.rows.length || result.rows.length > 512 ||
      result.columns.length !== 2 || result.columns.some((column, i) => column !== columns[dataset]?.[i])) {
    throw badHistory("invalid RRD host evidence");
  }
  const cadence = cadenceOf(result.observedStepSeconds);
  let previous = start;
  const rows = result.rows.map(({ time, values }, i) => {
    const seconds = time.getTime() / 1000;
    if (!Number.isSafeInteger(seconds) || seconds <= previous || seconds > end ||
        (i > 0 && seconds - previous !== cadence) ||
        values.length !== 2 || values.some(value => value !== null && !Number.isFinite(value))) {
      throw badHistory("invalid RRD host row");
    }
    previous = seconds;
    return Object.freeze({
      time: new Date(seconds * 1000), values: Object.freeze([values[0], values[1]] as const),
    });
  });
  return Object.freeze({
    device: Object.freeze({ member, version, build }),
    query: rrdQueryOf(selection),
    readStartedAt: new Date(collected),
    columns: Object.freeze([result.columns[0], result.columns[1]] as const),
    observedStepSeconds: cadence,
    rows: Object.freeze(rows),
  });
}
