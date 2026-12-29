// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { argumentError, localError, makeError, rangeError } from "./adaptor/errors.mjs";
import { readFromHost } from "./browser-host.mjs";
import { rrdDatasets } from "./driver/rrd.mjs";
import type { RrdArchive, RrdArchiveOrigin, RrdArchiveReceipt, RrdArchiveRequest } from "./profile/rrd-archive.mjs";

/** Capture from an authenticated host, including identity checks before and after the snapshot. */
export interface RrdArchiveCapture {
  readonly before: RrdArchiveOrigin;
  readonly after: RrdArchiveOrigin;
  readonly receipt: RrdArchiveReceipt;
  readonly data: Uint8Array;
}

/** A caller-qualified host that enforces the requested source and byte limit. */
export type HostedRrdArchiveReader = (
  request: RrdArchiveRequest, expected: RrdArchiveOrigin, signal?: AbortSignal,
) => PromiseLike<RrdArchiveCapture>;

/** The binary verifier exported by the initialized Wasm module. */
export type RrdArchiveVerifier = (metadata: string, data: Uint8Array) => Uint8Array;

let verifyArchive: RrdArchiveVerifier | undefined;

/** Registers the verifier that belongs to the current Wasm module. */
export function bindRrdArchiveVerifier(verify?: RrdArchiveVerifier): void {
  verifyArchive = verify;
}

function verifier(): RrdArchiveVerifier {
  if (!verifyArchive) {
    throw localError("unsupported", "bigip.call.no-native", "register the verifyRrdArchive Wasm export with useModule");
  }
  return verifyArchive;
}

function originOf(expected: RrdArchiveOrigin): RrdArchiveOrigin {
  const { authority, bootId } = expected ?? {};
  const { member, version, build } = expected?.device ?? {};
  if ([authority, bootId, member, version, build].some(part => typeof part !== "string" || !part.trim())) {
    throw argumentError("expected an RRD authority, physical member, version, build and boot");
  }
  return Object.freeze({ authority, device: Object.freeze({ member, version, build }), bootId });
}

function requestOf(request: RrdArchiveRequest): RrdArchiveRequest {
  const { dataset, maxBytes } = request ?? {};
  if (!rrdDatasets.includes(dataset) || !Number.isSafeInteger(maxBytes) || maxBytes <= 0 || maxBytes > 0xffffffff) {
    throw rangeError("expected a fixed RRD dataset and a positive Wasm byte limit");
  }
  return Object.freeze({ dataset, maxBytes });
}

function receiptOf(value: RrdArchiveReceipt): RrdArchiveReceipt {
  const { dataset, consistency, length, sha256 } = value ?? {};
  if (!rrdDatasets.includes(dataset) ||
      !["unverified", "immutable-snapshot", "coordinated-read"].includes(consistency) ||
      !Number.isSafeInteger(length) || length < 0 || length > 0xffffffff ||
      typeof sha256 !== "string" || !/^[0-9a-f]{64}$/i.test(sha256)) {
    throw localError("integrity", "bigip.rrd.archive-receipt", "invalid RRD snapshot receipt");
  }
  return Object.freeze({ origin: originOf(value.origin), dataset, consistency, length, sha256: sha256.toLowerCase() });
}

// Use intrinsic getters so cross-realm arrays work and a subclass cannot
// substitute its own buffer, byte range or reported length.
const typedArray = Object.getPrototypeOf(Uint8Array.prototype);
const tag = Object.getOwnPropertyDescriptor(typedArray, Symbol.toStringTag)!.get!;
const bufferOf = Object.getOwnPropertyDescriptor(typedArray, "buffer")!.get!;
const lengthOf = Object.getOwnPropertyDescriptor(typedArray, "byteLength")!.get!;
const offsetOf = Object.getOwnPropertyDescriptor(typedArray, "byteOffset")!.get!;
const bufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;

function imageOf(input: Uint8Array, maxBytes: number): Uint8Array {
  if (tag.call(input) !== "Uint8Array") throw argumentError("expected original RRD bytes in a Uint8Array");
  const buffer: ArrayBuffer = bufferOf.call(input);
  try {
    bufferLength.call(buffer);
  } catch {
    throw argumentError("RRD import requires an unshared ArrayBuffer");
  }
  const length: number = lengthOf.call(input);
  if (length > maxBytes) {
    throw localError("exhausted", "bigip.rrd.archive-size", "the RRD snapshot exceeds the selected byte limit");
  }
  return new Uint8Array(buffer, offsetOf.call(input), length);
}

function importCapture(
  verify: RrdArchiveVerifier, request: RrdArchiveRequest, expected: RrdArchiveOrigin, capture: RrdArchiveCapture,
): RrdArchive {
  const data = imageOf(capture.data, request.maxBytes);
  const receipt = receiptOf(capture.receipt);
  const metadata = JSON.stringify({
    ...request, expected, before: originOf(capture.before), after: originOf(capture.after), receipt,
  });
  let owned: Uint8Array;
  try {
    owned = verify(metadata, data);
  } catch (error) {
    // The Rust verifier throws the SDK's error record as JSON text.
    if (typeof error !== "string") throw error;
    throw makeError({ record: JSON.parse(error) });
  }
  return Object.freeze({ receipt, data: owned });
}

/**
 * Verify a saved trusted-host capture locally. The returned bytes are owned by the result.
 * The caller supplies the expected identity independently of the capture.
 */
export function importRrdArchive(
  request: RrdArchiveRequest, expected: RrdArchiveOrigin, capture: RrdArchiveCapture,
): RrdArchive {
  return importCapture(verifier(), requestOf(request), originOf(expected), capture);
}

/**
 * Read and verify an archive through an explicit host callback. Pass the configured
 * physical origin and byte ceiling. The SDK makes no network requests of its own.
 */
export async function readHostedRrdArchive(
  request: RrdArchiveRequest, expected: RrdArchiveOrigin, read: HostedRrdArchiveReader, signal?: AbortSignal,
): Promise<RrdArchive> {
  signal?.throwIfAborted();
  const verify = verifier();
  const selection = requestOf(request);
  const origin = originOf(expected);
  const capture = await readFromHost(() => read(selection, origin, signal), signal);
  signal?.throwIfAborted();
  return importCapture(verify, selection, origin, capture);
}
