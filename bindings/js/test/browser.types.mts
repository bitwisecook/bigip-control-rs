// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { importRrdArchive, readHostedRrdArchive, useModule } from "../dist/browser.mjs";
import type {
  HostedRrdArchiveReader, RrdArchive, RrdArchiveCapture, RrdArchiveOrigin, RrdArchiveRequest,
} from "../dist/browser.mjs";

declare const invoke: (request: string) => string;
declare const verifyRrdArchive: (metadata: string, data: Uint8Array) => Uint8Array;
declare const target: RrdArchiveOrigin;
declare const capture: RrdArchiveCapture;

useModule(invoke, { verifyRrdArchive });
const request: RrdArchiveRequest = { dataset: "cpu", maxBytes: 2 * 1024 * 1024 };
const result: RrdArchive = importRrdArchive(request, target, capture);
const image: Uint8Array = result.data;
const reader: HostedRrdArchiveReader = async (wanted, expected, signal) => {
  const maxBytes: number = wanted.maxBytes;
  const bootId: string = expected.bootId;
  signal?.throwIfAborted();
  void [maxBytes, bootId];
  return capture;
};
const live: Promise<RrdArchive> = readHostedRrdArchive(request, target, reader);
void [image, live];

// @ts-expect-error Raw images must carry both physical origin observations.
importRrdArchive(request, target, { receipt: capture.receipt, data: capture.data });
// @ts-expect-error The dataset is a bounded selector, not a path.
readHostedRrdArchive({ dataset: "/var/rrd/custom", maxBytes: 10 }, target, reader);
