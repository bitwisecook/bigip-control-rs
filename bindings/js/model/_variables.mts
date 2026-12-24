// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The value of a database variable, `sys.Db`, in its own type.

import type { InspectOptionsStylized } from "node:util";
import { native, unwrap } from "../adaptor/call.mjs";
import type { RawVariable } from "../adaptor/host.mjs";
import type { Place } from "../adaptor/view.mjs";
import { inspect, made, onlyLibrary } from "../internal.mjs";
import { Endpoint } from "./_values.mjs";

/** A value that the device has and that its range does not permit. */
export class OutsideRange {
  /** The text of the device. */
  readonly text: string;

  /** @internal */
  constructor(token: symbol, text: string) {
    onlyLibrary(token, "a read of a database variable gives an OutsideRange");
    this.text = text;
    Object.freeze(this);
  }

  toString(): string { return this.text; }
  toJSON(): string { return this.text; }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized): string {
    return `OutsideRange ${options.stylize(this.text, "string")}`;
  }
}

/**
 * The value of a database variable: a boolean for two opposite words such as `enable` and `disable`, a number, an
 * `Endpoint` without a port for an address, or a string for a word, for ports and for a text. A whole number that a
 * `number` cannot hold exactly is a `bigint`. It is null for no value.
 */
export type VariableValue = boolean | number | bigint | string | Endpoint | OutsideRange | null;

/** The values that the device permits for a database variable. `text` is the range for a person. */
export type VariableRange =
  | { readonly type: "words"; readonly words: readonly string[]; readonly text: string }
  /** A whole number. A limit is null if the device gives none. */
  | { readonly type: "integer"; readonly min: number | bigint | null; readonly max: number | bigint | null; readonly text: string }
  /** A text. The limits are numbers of characters. */
  | { readonly type: "text"; readonly min: number | null; readonly max: number | null; readonly text: string }
  /** `other` is a range that the library does not know. */
  | { readonly type: "address" | "ports" | "other"; readonly text: string };

const FLAG = 1;
const ADDRESS = 5;
const OUTSIDE = 8;
const RANGES = ["other", "words", "integer", "text", "address", "ports"] as const;

/** A number if it is exact, or else the `bigint`. */
const exact = (value: bigint): number | bigint => (Number.isSafeInteger(Number(value)) ? Number(value) : value);
const limit = (value: bigint | null): number | bigint | null => value === null ? null : exact(value);

const variable = ({ view, index }: Place, isDefault: boolean): RawVariable =>
  unwrap(native().viewVariable(view, index, isDefault));

export function variableValue(place: Place, isDefault: boolean): VariableValue {
  const { type, value } = variable(place, isDefault);
  if (typeof value === "bigint") return exact(value);
  if (typeof value !== "string" || type === FLAG) return value;
  if (type === ADDRESS) return Endpoint.parse(value);
  return type === OUTSIDE ? new OutsideRange(made, value) : value;
}

export function variableRange(place: Place): VariableRange {
  const { type, min, max, words, text } = unwrap(native().viewVariableRange(place.view, place.index));
  const name = RANGES[type] ?? "other";
  switch (name) {
    case "words": return Object.freeze({ type: name, words: Object.freeze(words), text });
    case "integer": return Object.freeze({ type: name, min: limit(min), max: limit(max), text });
    case "text": return Object.freeze({
      type: name, min: min === null ? null : Number(min), max: max === null ? null : Number(max), text,
    });
    default: return Object.freeze({ type: name, text });
  }
}
