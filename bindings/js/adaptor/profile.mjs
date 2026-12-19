// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// How the adaptor reaches one device, and the profile as the native module reads it.

import { asyncInSync, host, isAsyncFunction } from "./call.mjs";
import { bindingError } from "./errors.mjs";
import { FixtureDevice } from "./fixture.mjs";
import { keyBrand } from "./key.mjs";

/** How the adaptor reaches one device. */
export class Profile {
  #parts;

  constructor(token, parts) {
    if (token !== keyBrand) {
      throw new TypeError("use Profile.rest(driver), Profile.tmsh(fixture), Profile.ordered(parts) or "
        + "Profile.archive(name, content)");
    }
    this.#parts = parts;
    Object.freeze(this);
  }

  /**
   * iControl REST through a driver: a `FixtureDevice`, a `CustomRestDriver`, an object with `send(request)` and
   * `verifiesTls`, or a function that sends one request.
   */
  static rest(driver) {
    if (driver instanceof FixtureDevice) return new Profile(keyBrand, ["fixture", driver]);
    if (typeof driver === "function") return new Profile(keyBrand, ["driver", driver, false]);
    const send = host?.senderOf?.(driver) ?? (typeof driver?.send === "function" ? driver.send.bind(driver) : null);
    if (send === null) throw new TypeError("a driver has send(request), or is a function");
    return new Profile(keyBrand, ["driver", send, driver.verifiesTls === true]);
  }

  /** tmsh of a `FixtureDevice`, for tests. */
  static tmsh(fixture) {
    if (!(fixture instanceof FixtureDevice)) throw new TypeError("Profile.tmsh takes a FixtureDevice");
    return new Profile(keyBrand, ["tmsh", fixture]);
  }

  /**
   * One device through more than one driver, in this order, such as
   * `Profile.ordered([Profile.rest(driver), Profile.tmsh(fixture)])`. A read uses the next driver only when the one
   * before it did not send. A write goes through the first driver that carries the whole change; when none does, it
   * runs as ordered groups, which need `tx.acceptOrdered()`. The parts are REST or tmsh only.
   */
  static ordered(parts) {
    const list = [...parts];
    if (!list.every(part => part instanceof Profile)) {
      throw new TypeError("each part of an ordered profile is a Profile");
    }
    if (list.some(part => part._parts[0] === "archive")) {
      throw bindingError("invalid", "bigip.profile.drivers", "an ordered profile has parts that are REST or tmsh only");
    }
    return new Profile(keyBrand, ["ordered", Object.freeze(list)]);
  }

  /** An archive (UCS or SCF) from bytes. It is read-only. */
  static archive(name, content) {
    if (!(content instanceof Uint8Array)) throw new TypeError("the content of an archive is a Uint8Array");
    return new Profile(keyBrand, ["archive", String(name), content]);
  }

  /** For Adaptor.open. */
  get _parts() { return this.#parts; }
}

/** A profile as the native module reads it: `[kind, a, b]`. An ordered profile has a list of them. */
export function nativeProfile(profile, sync) {
  const [kind, a, b] = profile._parts;
  if (kind === "fixture" || kind === "tmsh") return [kind, a._handle, null];
  if (kind === "archive") return [kind, a, b];
  if (kind === "ordered") return [kind, a.map(part => nativeProfile(part, sync)), null];
  if (sync && isAsyncFunction(a)) throw asyncInSync("driver");
  return [kind, host?.driver(a, sync) ?? a, b];
}
