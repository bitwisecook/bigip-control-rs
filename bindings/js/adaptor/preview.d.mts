// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A preview of a transaction: the changes, the units and the blockers.

import type { BigipError } from "./errors.mjs";
import type { Key } from "./key.mjs";
import type { Value } from "./view.mjs";

/** One change of a preview. */
export interface Change {
  /** The object or the part. */
  readonly key: Key;
  readonly path: readonly string[];
  /** Such as `managed_change`, `pending` or `no_change`. */
  readonly classification: string;
  readonly before: Value | null;
  /** The edit: `set`, `clear`, `pending`, `secret` and others. */
  readonly operation: string;
  /** The value of the edit, or null. A secret has no value here. */
  readonly value: Value | null;
}

/** A step of the plan that has no inverse. */
export interface IrreversibleStep {
  /** `bigip.preview.irreversible`. */
  readonly code: string;
  /** The object of the step, or null. */
  readonly target: string | null;
  /** Why the step has no inverse. */
  readonly reason: string;
}

/** An owner that traffic uses and that changes in place, before the switch. */
export interface InPlaceOwner {
  /** The owner, such as an access profile. */
  readonly target: string | null;
  /** What the change does to traffic. */
  readonly reason: string;
}

/** What the plan cannot check and the program should. */
export interface PreviewWarning {
  readonly code: string;
  /** The object of the warning, or null. */
  readonly target: string | null;
  /** What to check. */
  readonly reason: string;
}

/** A group of an ordered plan: the keys that one driver changes in its own native transaction. */
export interface OrderedGroup {
  /** The driver, such as `rest` or `tmsh`. */
  readonly driver: string;
  readonly keys: readonly Key[];
}

/** A preview: the changes, the units and the blockers. It never changes. */
export class Preview {
  private constructor();
  /** Digest that a stored preview and an approval name. */
  readonly digest: string;
  /** True when nothing blocks the change. */
  readonly ready: boolean;
  readonly changes: readonly Change[];
  readonly blockers: readonly BigipError[];
  /** Each step that has no inverse. A commit refuses it until `tx.acceptIrreversible()`. */
  readonly irreversible: readonly IrreversibleStep[];
  /** Each owner that changes in place, after `tx.activation(key, "in-place")`. */
  readonly inPlace: readonly InPlaceOwner[];
  /** What the plan cannot check and the program should. It blocks nothing. */
  readonly warnings: readonly PreviewWarning[];
  /**
   * The ordered groups: empty when one driver carries the whole change as one switch. A commit refuses groups until
   * `tx.acceptOrdered()`.
   */
  readonly groups: readonly OrderedGroup[];
  readonly units: readonly unknown[];
  /** The objects that `tx.load()` must read before the change is ready, such as `ltm pool /P/web`. */
  readonly requirements: readonly string[];
  /** The whole preview, as the library gives it. */
  toJSON(): Record<string, unknown>;
}

/** The stored form of a preview, as JSON with no secret. */
export type StoredPreview = Record<string, unknown>;
