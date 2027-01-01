// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { observeTLSServing, tlsServingTrustRevision } from "bigip-control/adaptor";
import type { TLSHandshakeProof, TLSRollout, TLSServingOptions, TLSServingPath } from "bigip-control/adaptor";
import * as sync from "bigip-control/sync";

declare const rollout: TLSRollout;
declare const path: TLSServingPath;
declare const options: TLSServingOptions;

const revision: string = tlsServingTrustRevision(options.caPem);
const asynchronous: Promise<TLSHandshakeProof> = observeTLSServing(rollout, path, options, async connection => {
  const budget: number = await connection.remainingMs();
  return budget > 0 ? { selectorDigest: revision } : {};
});
const synchronous: TLSHandshakeProof = sync.observeTLSServing(rollout, path, options, connection => {
  const budget: number = connection.remainingMs();
  return budget > 0 ? { member: path.member } : {};
});
const observedAt: bigint = synchronous.observedAt;
// @ts-expect-error The sync entry requires synchronous attribution.
sync.observeTLSServing(rollout, path, options, async () => ({ member: path.member }));
void [asynchronous, observedAt];
