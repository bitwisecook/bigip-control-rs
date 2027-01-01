// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { rrdDatasets } from "../driver/rrd.mjs";
import type {
  RrdArchive, RrdArchiveConsistency, RrdArchiveOrigin, RrdArchiveProvider, RrdArchiveReceipt,
  RrdArchiveRequest, RrdArchiveStream,
} from "../profile/rrd-archive.mjs";
import { asyncInSync, host, isThenable, native, programFailed } from "./call.mjs";
import type { Start } from "./call.mjs";
import { argumentError, rangeError } from "./errors.mjs";
import type { DeviceHandle, SlotHandle } from "./host.mjs";

type OriginParts = readonly [authority: string, member: string, version: string, build: string, bootId: string];
type ReceiptParts = readonly [...OriginParts, dataset: number, consistency: number, length: number, sha256: string];
export type RawRrdArchive = readonly [...ReceiptParts, data: Uint8Array];
type Phase = "origin" | "open" | "read" | "receipt" | "close";

const consistencies: readonly RrdArchiveConsistency[] = ["unverified", "immutable-snapshot", "coordinated-read"];

function originParts(origin: RrdArchiveOrigin): OriginParts {
  const values = [origin?.authority, origin?.device?.member, origin?.device?.version,
    origin?.device?.build, origin?.bootId] as const;
  if (!values.every(value => typeof value === "string")) {
    throw argumentError("RRD archive origin requires an authority, physical member, version, build and boot");
  }
  return values;
}

function originOf([authority, member, version, build, bootId]: OriginParts): RrdArchiveOrigin {
  return Object.freeze({ authority, device: Object.freeze({ member, version, build }), bootId });
}

function receiptParts(receipt: RrdArchiveReceipt): ReceiptParts {
  const dataset = rrdDatasets.indexOf(receipt?.dataset);
  const consistency = consistencies.indexOf(receipt?.consistency);
  if (dataset < 0 || consistency < 0 || !Number.isSafeInteger(receipt?.length) || receipt.length < 0 ||
      typeof receipt.sha256 !== "string") {
    throw argumentError("invalid RRD snapshot receipt");
  }
  return [...originParts(receipt.origin), dataset, consistency, receipt.length, receipt.sha256];
}

function dispatch(
  provider: RrdArchiveProvider, expected: RrdArchiveOrigin, request: RrdArchiveRequest, sync: boolean,
): (slot: SlotHandle, phase: Phase, limit: number) => void {
  let stream: RrdArchiveStream | null = null;
  let reportedFailure = false;
  return (slot, phase, limit) => {
    const adaptor = native();
    const fail = (error: unknown): void => {
      const call = adaptor.slotFail(slot);
      if (!reportedFailure) {
        programFailed(call, "bigip.rrd.archive-provider", error);
        reportedFailure = true;
      }
    };
    const source = (): RrdArchiveStream => {
      if (stream === null) throw argumentError("the RRD snapshot is not open");
      return stream;
    };
    const answer = (value: unknown): void => {
      switch (phase) {
        case "origin":
          adaptor.slotRrdAnswer(slot, ...originParts(value as RrdArchiveOrigin));
          break;
        case "open": {
          const opened = value as RrdArchiveStream | null;
          if (!opened || typeof opened.read !== "function" || typeof opened.receipt !== "function" ||
              typeof opened.close !== "function") throw argumentError("expected an RRD snapshot stream");
          stream = opened;
          adaptor.slotRrdAnswer(slot);
          break;
        }
        case "read":
          if (!adaptor.slotRrdAnswer(slot, value as Uint8Array)) {
            fail(argumentError("an RRD stream must return at most the requested number of private bytes"));
          }
          break;
        case "receipt":
          adaptor.slotRrdAnswer(slot, ...receiptParts(value as RrdArchiveReceipt));
          break;
        case "close":
          stream = null;
          adaptor.slotRrdAnswer(slot);
          break;
      }
    };
    try {
      let value;
      switch (phase) {
        case "origin": value = provider.origin(); break;
        case "open": value = provider.open(expected, request); break;
        case "read": value = source().read(limit); break;
        case "receipt": value = source().receipt(); break;
        case "close": value = source().close(); break;
      }
      if (!isThenable(value)) {
        answer(value);
      } else if (sync) {
        // An open implementation that violates the sync contract may still
        // produce a resource. Close it once if the promise eventually settles.
        Promise.resolve(value).then(found => {
          if (phase === "open") return (found as RrdArchiveStream | null)?.close();
        }).catch(() => {});
        fail(asyncInSync("RRD archive provider"));
      } else {
        Promise.resolve(value).then(answer, fail).catch(fail);
      }
    } catch (error) {
      fail(error);
    }
  };
}

export function startRrdArchive(
  device: DeviceHandle, request: RrdArchiveRequest, expected: RrdArchiveOrigin, provider: RrdArchiveProvider,
): Start<RawRrdArchive> {
  const parts = originParts(expected);
  const dataset = rrdDatasets.indexOf(request?.dataset);
  const maxBytes = request?.maxBytes;
  if (dataset < 0 || !Number.isSafeInteger(maxBytes) || maxBytes <= 0) {
    throw rangeError("RRD archive requires a fixed dataset and a positive safe byte limit");
  }
  const scope = originOf(parts);
  const selected = Object.freeze({ dataset: rrdDatasets[dataset]!, maxBytes });
  return (sync, call) => native().deviceRrdArchive(sync, call, device, parts, dataset, maxBytes,
    host().bindCallback(dispatch(provider, scope, selected, sync)));
}

export function rrdArchiveOf(raw: RawRrdArchive): RrdArchive {
  const [authority, member, version, build, bootId, dataset, consistency, length, sha256, data] = raw;
  return Object.freeze({
    receipt: Object.freeze({
      origin: originOf([authority, member, version, build, bootId]), dataset: rrdDatasets[dataset]!,
      consistency: consistencies[consistency]!, length, sha256,
    }),
    data,
  });
}
