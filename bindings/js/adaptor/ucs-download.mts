// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { DeviceIdentity } from "../profile/profile.mjs";
import { host, native } from "./call.mjs";
import type { Start } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import type { DeviceHandle } from "./host.mjs";

/** A reviewed encrypted UCS and the expected physical REST member. */
export interface EncryptedUCSRequest extends Readonly<DeviceIdentity> {
  readonly name: string;
  readonly size: number | bigint;
  readonly sha256: string;
}

/** Evidence returned after the digest, member identity and staging flush are verified. */
export interface EncryptedUCSReceipt extends Readonly<DeviceIdentity> {
  readonly size: bigint;
  readonly sha256: string;
}

/** Private staging. Accept each part in full before returning or resolving. Throw on failure. */
export interface UCSStaging<Result = void | PromiseLike<void>> {
  write(bytes: Uint8Array): Result;
  flush(): Result;
}

/** Limits total bytes written to staging. */
export interface EncryptedUCSOptions {
  readonly maxBytes: number | bigint;
}

export const ucsOptionNames = ["maxBytes"] as const;

export function downloadUCS(
  device: DeviceHandle, request: EncryptedUCSRequest, staging: UCSStaging, maxBytes: number | bigint,
): Start<EncryptedUCSReceipt> {
  const { member, version, build, name, size, sha256 } = request ?? {};
  if (![member, version, build, name, sha256].every(text => typeof text === "string" && text !== "" && !text.includes("\0"))) {
    throw argumentError("a reviewed UCS requires a member, version, build, name and digest");
  }
  if (typeof staging?.write !== "function" || typeof staging.flush !== "function") {
    throw argumentError("UCS staging needs write and flush methods");
  }
  return (sync, call) => native().deviceDownloadEncryptedUCS(sync, call, device,
    member, version, build, name, size, sha256, maxBytes, host().staging(staging, sync));
}

export const ucsReceipt = (value: EncryptedUCSReceipt): EncryptedUCSReceipt => Object.freeze(value);
