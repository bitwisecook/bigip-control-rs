// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { createHash } from "node:crypto";
import { offline } from "../adaptor/call.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import { copyTLSWire } from "./tls-handshake-receipt.mjs";
import type { TLSHandshakeReceipt, TLSHandshakeReview } from "./tls-handshake-receipt.mjs";
import { inspectTLSHandshake, inspectTLSHandshakeSync } from "./tls-handshake.mjs";
import type { TLSInspection, TLSSocketAddress } from "./tls-handshake.mjs";

type SocketPair = { local: TLSSocketAddress; peer: TLSSocketAddress };

function socket({ ip, port, scopeId }: TLSSocketAddress): string {
  const address = scopeId === 0 ? ip : `${ip}%${scopeId}`;
  return ip.includes(":") ? `[${address}]:${port}` : `${address}:${port}`;
}

function prepare(input: TLSHandshakeReview, caPem: string) {
  if (typeof caPem !== "string" || caPem.length > 256 * 1024) {
    throw rangeError("expected bounded explicit PEM trust roots");
  }
  const review = copyTLSWire(input);
  offline("tls_handshake_prepare", { review, caPem });
  const { endpoint, verificationName, sni, timeoutMs } = review.target;
  return { review, endpoint, settings: { verificationName, sni, timeoutMs, caPem } };
}

function seal(review: TLSHandshakeReview, observed: TLSInspection<SocketPair>): TLSHandshakeReceipt {
  const { endpoint, verifiedName, sni, startedAtUnixNs, trustRootsSHA256, leafDER } = observed.handshake;
  const receipt = copyTLSWire({
    target: { ...review.target, endpoint, sni, verificationName: verifiedName },
    local: socket(observed.result.local),
    peer: socket(observed.result.peer),
    startedAtUnixNs: startedAtUnixNs.toString(),
    trustRootsSHA256: Buffer.from(trustRootsSHA256).toString("hex"),
    leafSHA256: createHash("sha256").update(leafDER).digest("hex"),
    leafDER: Buffer.from(leafDER).toString("hex"),
  });
  offline("tls_handshake_verify", { review, receipt });
  return receipt;
}

const addresses = ({ local, peer }: SocketPair): SocketPair => ({ local, peer });

/** Capture one fresh verified TLS handshake for an authorized host. Sends no application bytes. */
export async function captureTLSHandshake(review: TLSHandshakeReview, caPem: string): Promise<TLSHandshakeReceipt> {
  const request = prepare(review, caPem);
  return seal(request.review, await inspectTLSHandshake(request.endpoint, request.settings, addresses));
}

/** The synchronous native capture. The socket is closed before the receipt is returned. */
export function captureTLSHandshakeSync(review: TLSHandshakeReview, caPem: string): TLSHandshakeReceipt {
  const request = prepare(review, caPem);
  return seal(request.review, inspectTLSHandshakeSync(request.endpoint, request.settings, addresses));
}
