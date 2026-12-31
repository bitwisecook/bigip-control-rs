// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { EncryptedUCSReceipt, EncryptedUCSRequest } from "./adaptor/ucs-download.mjs";
import { argumentError, localError, rangeError } from "./adaptor/errors.mjs";
import { readFromHost } from "./browser-host.mjs";

/** An independent review of one encrypted UCS transfer by an enrolled host. */
export interface EncryptedUCSReview {
  readonly authority: string;
  readonly requestId: string;
  readonly request: EncryptedUCSRequest;
  readonly maxBytes: number | bigint;
}

/** JSON-compatible review passed to the authenticated host. Counts are decimal unsigned integers. */
export interface HostedEncryptedUCSRequest extends Omit<EncryptedUCSReview, "request" | "maxBytes"> {
  readonly request: Omit<EncryptedUCSRequest, "size"> & { readonly size: string };
  readonly maxBytes: string;
}

/** A host's binding of a native receipt to the request and its archive. */
export interface HostedEncryptedUCSReceipt {
  readonly version: 1;
  readonly authority: string;
  readonly requestId: string;
  readonly name: string;
  readonly receipt: Omit<EncryptedUCSReceipt, "size"> & { readonly size: string };
}

/** A caller-authenticated host authorized to stage the archive in private storage. */
export type HostedEncryptedUCSReader = (
  request: HostedEncryptedUCSRequest, signal?: AbortSignal,
) => PromiseLike<HostedEncryptedUCSReceipt>;

/** Checked metadata for one archive staged by that host. */
export interface EncryptedUCSEvidence extends EncryptedUCSReceipt {
  readonly authority: string;
  readonly requestId: string;
  readonly name: string;
}

const u64Max = (1n << 64n) - 1n;

function byteCount(value: number | bigint): bigint {
  if (typeof value !== "bigint" && !Number.isSafeInteger(value)) {
    throw rangeError("use a safe integer or bigint for the UCS byte count");
  }
  const count = BigInt(value);
  if (count < 1n || count > u64Max) throw rangeError("the UCS byte count must be a positive unsigned 64-bit integer");
  return count;
}

const scopeText = (value: unknown): value is string =>
  typeof value === "string" && value.length <= 1024 && value.trim().length > 0 && !/[\x00-\x1f\x7f]/.test(value);
const digestText = (value: unknown): value is string => typeof value === "string" && value.length === 64 && /^[a-f\d]{64}$/i.test(value);

function approved(review: EncryptedUCSReview): HostedEncryptedUCSRequest {
  const { authority, requestId, request, maxBytes } = review ?? {};
  const { member, version, build, name, size, sha256 } = request ?? {};
  if (!scopeText(authority) || !scopeText(requestId) || !scopeText(member) || !scopeText(version) || !scopeText(build)) {
    throw argumentError("the UCS review needs an authority, request ID, physical member, version and build");
  }
  if (typeof name !== "string" || !/^[a-z\d_][a-z\d_.-]{0,127}$/i.test(name) || !name.endsWith(".ucs")) {
    throw argumentError("the encrypted download needs a UCS basename");
  }
  if (!digestText(sha256)) throw argumentError("the UCS review needs a SHA-256 digest");
  const count = byteCount(size);
  const limit = byteCount(maxBytes);
  if (count > limit) throw rangeError("the reviewed archive exceeds the selected UCS byte limit");
  return Object.freeze({ authority, requestId, maxBytes: limit.toString(), request: Object.freeze({
    member, version, build, name, size: count.toString(), sha256: sha256.toLowerCase(),
  }) });
}

function admit(review: HostedEncryptedUCSRequest, capture: HostedEncryptedUCSReceipt): EncryptedUCSEvidence {
  const { version: schema, authority, requestId, name, receipt } = capture ?? {};
  const { member, version, build, size, sha256 } = receipt ?? {};
  const expected = review.request;
  if (schema !== 1 || requestId !== review.requestId || name !== expected.name) {
    throw argumentError("the host receipt must name the reviewed UCS request and archive");
  }
  if (authority !== review.authority || member !== expected.member || version !== expected.version || build !== expected.build) {
    throw localError("integrity", "bigip.device.identity-changed", "the host receipt does not match the reviewed UCS device");
  }
  if (size !== expected.size) {
    throw localError("integrity", "bigip.file.range", "the host receipt does not match the reviewed UCS byte count");
  }
  if (!digestText(sha256) || sha256.toLowerCase() !== expected.sha256) {
    throw localError("integrity", "bigip.file.digest", "the host receipt does not match the reviewed UCS digest");
  }
  return Object.freeze({ authority, requestId, name, member, version, build, size: BigInt(size), sha256: expected.sha256 });
}

/** Checks receipt metadata received through an authenticated host channel against an independent review. */
export function importEncryptedUCSReceipt(review: EncryptedUCSReview, capture: HostedEncryptedUCSReceipt): EncryptedUCSEvidence {
  return admit(approved(review), capture);
}

/** Requests one native receipt through an explicit host callback and checks it against the review. */
export async function readHostedEncryptedUCS(
  review: EncryptedUCSReview, read: HostedEncryptedUCSReader, signal?: AbortSignal,
): Promise<EncryptedUCSEvidence> {
  signal?.throwIfAborted();
  const selection = approved(review);
  return admit(selection, await readFromHost(() => read(selection, signal), signal));
}
