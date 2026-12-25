// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// What the compiler knows after a test of a value, and the options that it refuses. `tsc` checks this file.

import {
  Connection, type Adaptor, type AnyBigipError, type Change, type Delivery, type Device, type LoadOptions,
  type Outcome, type Preview, type ReadyPreview, type RetryAdvice, type Run, type RunState, type Transaction,
  type Draft, type ObjectStatus, type UnavailableError, defineWorkload, isBigipError,
  type NetworkChange, type OnboardingChanges, type OnboardingEntry, type OnboardingPreview, type Readiness,
} from "bigip-control";
import type * as sync from "bigip-control/sync";

declare const adaptor: Adaptor, device: Device, tx: Transaction, preview: Preview, outcome: Outcome, run: Run;
declare const syncAdaptor: sync.Adaptor, syncTx: sync.Transaction, syncOutcome: sync.Outcome;

// Options
// @ts-expect-error A load has a kind or keys.
void device.load({});
// @ts-expect-error A load does not have both.
void device.load({ kind: "ltm/pool", keys: [] });
// @ts-expect-error A misspelt name.
device.transaction({ requestID: "a" });
// @ts-expect-error The main entry has a signal.
void tx.commit({ timeout: 5 });
// @ts-expect-error The sync entry has a timeout.
syncTx.commit({ signal: AbortSignal.timeout(5) });
export const pools = (signal?: AbortSignal) => device.load({ kind: "ltm/pool", signal });
export const named = (requestId?: string, owner?: string) => device.transaction({ requestId, owner });
export const trusted = (caFile?: string, verifyTls?: boolean) =>
  Connection.https("bigip.example", "admin", { caFile, verifyTls });
export const options: LoadOptions = { kind: "ltm/pool" };

// Lookups
adaptor.runForRequest("a") satisfies Promise<Run | null>;
tx.findRun() satisfies Promise<Run | null>;
syncAdaptor.runForRequest("a") satisfies sync.Run | null;
syncTx.findRun({ timeout: 5 }) satisfies sync.Run | null;

// Previews and outcomes
declare function approve(preview: ReadyPreview): void;
if (preview.ready) {
  approve(preview);
  preview.blockers satisfies readonly [];
  preview.requirements satisfies readonly [];
} else {
  // @ts-expect-error A blocked preview has no approval.
  approve(preview);
  preview.blockers satisfies readonly AnyBigipError[];
}
if (outcome.committed) outcome.attempt satisfies string;
else outcome.attempt satisfies null;
if (outcome.state === "committed") outcome.attempt satisfies string;
else outcome.state satisfies "satisfied";
if (syncOutcome.committed) syncOutcome.attempt satisfies string;
outcome.run satisfies Run;
syncOutcome.run satisfies sync.Run;

// Closed sets
// @ts-expect-error The set is closed.
export const wrong: Delivery = "sent";

export function next(state: RunState): "wait" | "done" | "ended" {
  switch (state) {
    case "admitted": case "prepared": case "in-doubt": return "wait";
    case "committed": case "satisfied": return "done";
    case "not-committed": case "refused": case "lost-race": case "stopped": return "ended";
    default: return state satisfies never;
  }
}

export function verb(change: Change): string {
  switch (change.operation) {
    case "set": case "clear": case "add": case "delete": case "secret": return change.classification;
    default: return change.operation satisfies never;
  }
}

export function again(advice: RetryAdvice): boolean {
  switch (advice) {
    case "never": case "inspect-attempt": case "operator-action": return false;
    case "refresh": case "after-delay": return true;
    default: return advice satisfies never;
  }
}

// Errors
export function advice(error: AnyBigipError): string {
  switch (error.kind) {
    case "in-doubt": return `ask ${error.run.id}`;
    case "partial": return `${error.outcomes.length} items`;
    case "lost-race": return `lost to ${error.winner}`;
    case "error": break;
    default: return error satisfies never;
  }
  switch (error.class) {
    case "refused": return `step ${error.step}`;
    case "unavailable": return (error satisfies UnavailableError).code;
    case "invalid": return error.message;
    case "unsupported": case "missing-input": case "unauthenticated": case "denied": case "not-found": case "conflict":
    case "stale": case "exhausted": case "deadline": case "cancelled": case "integrity": case "internal":
    case "unknown": return error.code;
    default: return error satisfies never;
  }
}

export function classOnly(error: AnyBigipError): void {
  // @ts-expect-error An error in doubt keeps the class of its last try, so this can be an InDoubtError.
  if (error.class === "unavailable") error satisfies UnavailableError;
}

export async function reason(): Promise<string | null> {
  try {
    const { cause } = await run.status();
    return cause && advice(cause);
  } catch (error) {
    if (isBigipError(error)) return advice(error);
    throw error;
  }
}

// Workloads
const shop = defineWorkload({
  version: 1, application: "shop", owner: "payments",
  components: {
    listener: { kind: "ltm/virtual", role: "edge", name: "/P/shop", uses: { "default-pool": "service" } },
    service: { kind: "ltm/pool", role: "inside", name: "/P/shop_pool", spec: { "load-balancing-mode": "ratio-member" } },
  },
});
declare const syncDevice: sync.Device, status: ObjectStatus;
const draft: Draft = device.workloads.native(shop, { placement: { edge: "a", inside: "a" }, requestId: "a" });
// @ts-expect-error A workload has no object edits.
draft.set(device.key("ltm/pool", "/P/x"), "description", "x");
// @ts-expect-error The placement has no authority for `inside`.
device.workloads.native(shop, { placement: { edge: "a" }, requestId: "a" });
// @ts-expect-error The document has no role `edgy`.
device.workloads.native(shop, { placement: { edge: "a", inside: "a", edgy: "a" }, requestId: "a" });
// @ts-expect-error The request ID is necessary.
device.workloads.native(shop, { placement: { edge: "a", inside: "a" } });
device.workloads.native("version: 1", { placement: { any: "a" }, requestId: "a" });
syncDevice.workloads.native(shop, { placement: { edge: "a", inside: "a" }, requestId: "a" }) satisfies sync.Draft;
syncDevice.workloads.status(shop, { placement: { edge: "a", inside: "a" } }) satisfies readonly ObjectStatus[];
if (status.state === "unknown") status.noStatus satisfies "unsupported" | "denied" | "not-reported" | "other";
else status.noStatus satisfies null;
tx satisfies Draft;
// @ts-expect-error The stored form does not say which kind of draft it was.
device.restore("{}") satisfies Transaction;

defineWorkload({
  version: 1, application: "shop", owner: "payments",
  components: {
    // @ts-expect-error No component has the name `servce`.
    listener: { kind: "ltm/virtual", role: "edge", uses: { "default-pool": "servce" } },
    service: { kind: "ltm/pool" },
  },
});

// Baseline
declare const changes: OnboardingChanges;
for (const change of changes.fields) {
  if (change.effect === "unclear") change.reason satisfies string;
  // @ts-expect-error only an unclear effect has a reason
  else void change.reason;
  if (change.effect === "secret") change.after satisfies null;
}

declare const onboarding: OnboardingPreview;
if (onboarding.previous.state === "applied") onboarding.previous.entries satisfies readonly OnboardingEntry[];
for (const effect of onboarding.sideEffects) {
  effect.text satisfies string;
  switch (effect.kind) {
    case "remove": case "may-remove": case "create": effect.name satisfies string; break;
    case "remove-communities": case "create-communities": effect.count satisfies number; break;
    case "other-communities": effect.device satisfies number; break;
    case "module": effect.to satisfies string; break;
    default: effect satisfies never;
  }
}

declare const readiness: Readiness;
if (readiness.configurationReady) readiness.mcpPhase satisfies "running";
// @ts-expect-error A flag that the device did not give is null, and null is not false.
readiness.provision satisfies boolean;
device.baseline.provision({ requestId: "a", module: "asm", level: "nominal" }) satisfies Draft;
// @ts-expect-error No device has this level.
device.baseline.provision({ requestId: "a", module: "asm", level: "maximum" });
// @ts-expect-error The request ID is necessary.
device.baseline.uninstallPackage({ package: "example-worker-1.2.0-0001.noarch" });
// @ts-expect-error A package needs the digest of its staged file.
device.baseline.installPackage({ requestId: "a", package: "example-worker-1.2.0-0001.noarch" });
// @ts-expect-error NTP has `servers`.
({ service: "ntp", nameServers: ["192.0.2.1"] }) satisfies NetworkChange;
device.baseline.setNetwork({ requestId: "a", service: "dns", search: undefined });
const ntp = await device.baseline.network("ntp");
ntp.servers satisfies readonly string[] | null;
// @ts-expect-error The lists of DNS are not in NTP.
ntp.search;
syncDevice.baseline.network("dns").nameServers satisfies readonly string[] | null;
syncDevice.baseline.setNetwork({ requestId: "a", service: "ntp", servers: [] }) satisfies sync.Draft;
