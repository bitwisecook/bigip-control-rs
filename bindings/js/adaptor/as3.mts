// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// What a comparison with AS3 and a rendered FAST application give, and the temporary files of a deployment.

import { made, onlyLibrary } from "../internal.mjs";
import { argumentError } from "./errors.mjs";
import type { FastHandle, RawFastApplication } from "./host.mjs";
import { keyFrom } from "./key.mjs";
import type { Key } from "./key.mjs";

/** A word that this version knows, or a word of a later version. */
type Open<W extends string> = W | (string & {});

/** One object that a request to AS3 makes, changes or deletes. It has no value. */
export interface TenantChange {
  readonly effect: Open<"create" | "change" | "delete">;
  readonly key: Key;
  /** The properties that change, with their names in tmsh. */
  readonly properties: readonly string[];
  /** Only secrets differ. AS3 encrypts a secret again for each request, so the secret can be the same one. */
  readonly onlySecrets: boolean;
}

/** What a comparison found for one AS3 tenant. */
export interface TenantReview {
  /** The tenant, which is also the partition. */
  readonly tenant: string;
  /** The version of AS3, such as `3.56.0-10`. */
  readonly version: string;
  /** The key of the stored declaration, or null if AS3 has none. */
  readonly lockKey: string | null;
  /** What the request does. */
  readonly changes: readonly TenantChange[];
  /** How the device differs from the last declaration before the request. */
  readonly drift: readonly TenantChange[];
}

/** A temporary file that an AS3 deployment made. */
export interface TemporaryFile {
  readonly path: string;
  readonly state: Open<"removed" | "left">;
  /** Why the file stays, or null for a file that was removed. */
  readonly reason: Open<
    "was-there-before" | "other-request" | "no-tenant-in-name" | "in-doubt" | "no-access" | "failed"
  > | null;
}

interface RawTenantChange {
  readonly effect: string;
  readonly kind: string;
  readonly path: string;
  readonly properties: readonly string[];
  readonly only_secrets: boolean;
}

interface RawTenantReview {
  readonly tenant: string;
  readonly version: string;
  readonly lock_key?: string | null;
  readonly changes: readonly RawTenantChange[];
  readonly drift: readonly RawTenantChange[];
}

const changesOf = (raw: readonly RawTenantChange[]): readonly TenantChange[] => Object.freeze(
  raw.map(({ effect, kind, path, properties, only_secrets }) => Object.freeze({
    effect, key: keyFrom({ kind, name: path }), properties: Object.freeze(properties), onlySecrets: only_secrets,
  })));

export const reviewsOf = (json: string): readonly TenantReview[] => Object.freeze(
  (JSON.parse(json) as readonly RawTenantReview[]).map(({ tenant, version, lock_key, changes, drift }) =>
    Object.freeze({
      tenant, version, lockKey: lock_key ?? null, changes: changesOf(changes), drift: changesOf(drift),
    })));

export const temporaryFilesOf = (json: string): readonly TemporaryFile[] => Object.freeze(
  (JSON.parse(json) as readonly TemporaryFile[]).map(({ path, state, reason }) =>
    Object.freeze({ path, state, reason: reason ?? null })));

export let fastOf: (raw: RawFastApplication) => FastApplication;
export let fastHandle: (value: unknown) => FastHandle;

/** An application that FAST rendered, from `device.workloads.renderFast`. */
export class FastApplication {
  readonly #handle: FastHandle;
  /** The name of the template, such as `examples/simple_tcp`. */
  readonly template: string;
  /** The tenant, which is also the partition. */
  readonly tenant: string;
  /** The name of the application in the tenant. */
  readonly name: string;
  /** The AS3 declaration with only this application, as JSON text with a token for each secret. */
  readonly declaration: string;

  static {
    fastOf = raw => new FastApplication(made, raw);
    fastHandle = value => {
      if (value === null || typeof value !== "object" || !(#handle in value)) {
        throw argumentError("expected a FastApplication from workloads.renderFast()");
      }
      return value.#handle;
    };
  }

  private constructor(token: typeof made, [handle, template, tenant, name, declaration]: RawFastApplication) {
    onlyLibrary(token, "a FAST application comes from workloads.renderFast()");
    this.#handle = handle;
    this.template = template;
    this.tenant = tenant;
    this.name = name;
    this.declaration = declaration;
    Object.freeze(this);
  }
}
