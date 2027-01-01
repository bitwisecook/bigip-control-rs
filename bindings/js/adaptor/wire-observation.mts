// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Typed copies of observation records from the native protocol and Wasm.

import type { RawKey, RawObject } from "./host.mjs";
import type { Field, ObjectClassification, Value } from "./view.mjs";

type WireValue =
  | { readonly type: "integer"; readonly value: string }
  | { readonly type: "list"; readonly value: readonly WireValue[] }
  | Exclude<Value, { type: "integer" | "list" }>;

type WireField =
  | { readonly state: "known"; readonly value: WireValue }
  | { readonly state: "opaque"; readonly raw: string | null }
  | { readonly state: "null" | "unset" | "unread" };

export interface WireObject {
  readonly key: RawKey;
  readonly source: string;
  readonly presence: RawObject["presence"];
  readonly revision: string | null;
  readonly classification?: ObjectClassification<string>;
  readonly fields: Readonly<Record<string, WireField>>;
  readonly parts: readonly (readonly [string, WireObject])[];
  /** The nested blocks of each field that has some. */
  readonly blocks?: readonly (readonly [string, readonly WireObject[]])[];
}

function value(raw: WireValue): Value {
  switch (raw.type) {
    case "integer": return { type: "integer", value: BigInt(raw.value) };
    case "list": return { type: "list", items: raw.value.map(value), text: null };
    default: return raw;
  }
}

function field([name, raw]: [string, WireField]): Field {
  switch (raw.state) {
    case "known": return { name, state: "known", value: value(raw.value) };
    case "opaque": return { name, state: "opaque", text: raw.raw };
    default: return { name, state: raw.state };
  }
}

export function observation(raw: WireObject, parent: RawKey | null = null): RawObject {
  const { source, presence, revision, classification, fields, parts, blocks = [] } = raw;
  // The record of a part has no key of its owner.
  const key = parent === null ? raw.key : { ...raw.key, parent };
  return {
    key, source, presence, revision: revision === null ? null : BigInt(revision),
    classification: classification && classification.kind !== "unknown"
      ? { ...classification, revision: classification.revision === null ? null : BigInt(classification.revision) }
      : { kind: "unknown" },
    fields: Object.entries(fields).map(field), parts: parts.map(([name, part]) => [name, observation(part, key)]),
    blocks: blocks.map(([name, list]) => [name, list.map(block => observation(block, key))]),
  };
}
