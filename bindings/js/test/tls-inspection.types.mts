// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { inspectTLSHandshake, type TLSInspection } from "../dist/index.mjs";
import { inspectTLSHandshake as inspectSync } from "../dist/sync/index.mjs";

const options = { verificationName: "example.com", sni: "send", caPem: "", timeoutMs: 1000 } as const;

export const asyncInspection: Promise<TLSInspection<string>> = inspectTLSHandshake(
  "127.0.0.1:443", options, async connection => {
    const data: Uint8Array = await connection.read(2048);
    const count: number = await connection.write(data);
    return String(count);
  },
);

export const syncInspection: TLSInspection<number> = inspectSync("127.0.0.1:443", options, connection => {
  const budget: number = connection.remainingMs();
  connection.flush();
  return budget;
});
