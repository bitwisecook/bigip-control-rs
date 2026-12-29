// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A preview of a transaction: the changes, the units and the blockers.

import { frozen } from "../internal.mjs";
import { makeError } from "./errors.mjs";
import type { AnyBigipError } from "./errors.mjs";
import type { RawPreview } from "./host.mjs";
import { keyFrom } from "./key.mjs";
import type { Key } from "./key.mjs";
import type { Value } from "./view.mjs";

/** One change of a preview. */
export interface Change {
  /** The object or the part. */
  readonly key: Key;
  readonly path: readonly string[];
  readonly classification: "managed_change" | "no_change" | "pending";
  readonly before: Value | null;
  /** The edit. A pending value is a `set` with the classification `pending`. */
  readonly operation: "set" | "clear" | "add" | "delete" | "secret";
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

/** What each preview has. */
interface PreviewFields {
  /** Digest that a stored preview and an approval name. */
  readonly digest: string;
  readonly changes: readonly Change[];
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
  /** The whole preview, as the library gives it. */
  toJSON(): Record<string, unknown>;
}

/** Nothing blocks the change. */
export interface ReadyPreview extends PreviewFields {
  readonly ready: true;
  readonly blockers: readonly [];
  readonly requirements: readonly [];
}

/** Blockers stop the change, or requirements are not read yet. Either list can be empty, but not both. */
export interface BlockedPreview extends PreviewFields {
  readonly ready: false;
  readonly blockers: readonly AnyBigipError[];
  /** The objects that `tx.load()` must read before the change is ready, such as `ltm pool /P/web`. */
  readonly requirements: readonly string[];
}

/** A preview never changes. Test `ready` first. */
export type Preview = ReadyPreview | BlockedPreview;

/** The stored form of a preview, as JSON with no secret. */
export type StoredPreview = Record<string, unknown>;

/** The document of a preview, as the library gives it. */
interface PreviewDocument extends Record<string, unknown> {
  readonly irreversible?: readonly IrreversibleStep[];
  readonly in_place?: readonly InPlaceOwner[];
  readonly warnings?: readonly PreviewWarning[];
  readonly units?: readonly unknown[];
  readonly requirements?: readonly string[];
}

const step = ({ code, target, reason }: IrreversibleStep): IrreversibleStep => ({ code, target, reason });

const PreviewClass = class Preview implements PreviewFields {
  readonly #json: PreviewDocument;
  readonly digest: string;
  readonly ready: boolean;
  readonly changes: readonly Change[];
  readonly blockers: readonly AnyBigipError[];
  readonly irreversible: readonly IrreversibleStep[];
  readonly inPlace: readonly InPlaceOwner[];
  readonly warnings: readonly PreviewWarning[];
  readonly units: readonly unknown[];
  readonly requirements: readonly string[];
  readonly groups: readonly OrderedGroup[];

  constructor(raw: RawPreview) {
    const json: PreviewDocument = raw.json ? JSON.parse(raw.json) : {};
    this.#json = json;
    this.digest = raw.digest;
    this.ready = raw.ready;
    this.changes = Object.freeze(raw.changes.map(({ key, ...rest }) => Object.freeze({ key: keyFrom(key), ...frozen(rest) })));
    this.blockers = Object.freeze(raw.blockers.map(blocker => makeError(blocker)));
    this.irreversible = frozen((json.irreversible ?? []).map(step));
    this.inPlace = frozen((json.in_place ?? []).map(({ target, reason }) => ({ target, reason })));
    this.warnings = frozen((json.warnings ?? []).map(step));
    this.units = frozen(json.units ?? []);
    this.requirements = frozen(json.requirements ?? []);
    this.groups = Object.freeze((raw.groups ?? []).map(group => Object.freeze({
      driver: group.driver,
      keys: Object.freeze(group.keys.map(keyFrom)),
    })));
    Object.freeze(this);
  }

  toJSON(): Record<string, unknown> { return structuredClone(this.#json); }
};

export const previewOf = (raw: RawPreview): Preview => new PreviewClass(raw) as Preview;
