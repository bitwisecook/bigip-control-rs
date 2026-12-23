// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A preview of a transaction: the changes, the units and the blockers.

import { frozen } from "../internal.mjs";
import { makeError } from "./errors.mjs";
import { keyFrom } from "./key.mjs";

/** A preview: the changes, the units and the blockers. It never changes. */
export class Preview {
  #json;

  constructor(raw) {
    const json = raw.json ? JSON.parse(raw.json) : {};
    this.#json = json;
    /** Digest that a stored preview and an approval name. @readonly */
    this.digest = raw.digest;
    /** True when nothing blocks the change. @readonly */
    this.ready = raw.ready;
    /** Each change. @readonly */
    this.changes = Object.freeze(raw.changes.map(({ key, ...rest }) => Object.freeze({ key: keyFrom(key), ...frozen(rest) })));
    /** Each reason that blocks the change. @readonly */
    this.blockers = Object.freeze(raw.blockers.map(blocker => makeError(blocker)));
    /** Each step that has no inverse: `{ code, target, reason }`. A commit refuses it until an accept. @readonly */
    this.irreversible = frozen((json.irreversible ?? []).map(({ code, target, reason }) => ({ code, target, reason })));
    /** Each owner that traffic uses and that changes in place, before the switch: `{ target, reason }`. @readonly */
    this.inPlace = frozen((json.in_place ?? []).map(({ target, reason }) => ({ target, reason })));
    /** What the plan cannot check and the program should: `{ code, target, reason }`. It blocks nothing. @readonly */
    this.warnings = frozen((json.warnings ?? []).map(({ code, target, reason }) => ({ code, target, reason })));
    /** The units of the change. @readonly */
    this.units = frozen(json.units ?? []);
    /** What the change needs. @readonly */
    this.requirements = frozen(json.requirements ?? []);
    /**
     * The ordered groups, each `{ driver, keys }`: empty when one driver carries the whole change as one switch. A
     * commit refuses groups until an accept. @readonly
     */
    this.groups = Object.freeze((raw.groups ?? []).map(group => Object.freeze({
      driver: group.driver,
      keys: Object.freeze(group.keys.map(keyFrom)),
    })));
    Object.freeze(this);
  }

  /** The whole preview, as the library gives it. */
  toJSON() { return structuredClone(this.#json); }
}
