// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of the adaptor in both entries. `tsc` checks this file, and `node` runs it.

import {
  Adaptor, BigipError, Connection, FixtureDevice, InDoubtError, InvalidError, Pending, RefusedError,
  RestDriver, SecretToken, TmctlDriver, TmshDriver, isRetryable, type AttemptRecord, type Claim, type DeviceRef, type OperationRef, type Field, type InPlaceOwner, type PresentCopy, type IrreversibleStep, type ObservedObject, type Outcome, type Prepared, type Preview, type PreviewWarning,
  type Statistics,
  type OrderedGroup, type Run, type RunStatus, type SourceDifference, type SourceValue, type Value, type View,
} from "bigip-control";
import { CachedDriver, ListDriver } from "bigip-control/driver";
import * as sync from "bigip-control/sync";

function check(condition: boolean, message: string): void {
  if (!condition) throw new Error(message);
}

function refuses(call: () => unknown, code: string): void {
  try {
    call();
  } catch (error) {
    if (error instanceof BigipError && error.code === code) return;
    throw error;
  }
  throw new Error(`expected ${code}`);
}

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";

function ratioOf(observed: ObservedObject | undefined): bigint | null {
  const field: Field | undefined = observed?.parts.get(WEB1)?.field("ratio");
  if (field?.state !== "known") return null;
  const value: Value = field.value;
  return value.type === "integer" ? value.value : null;
}

const lab = FixtureDevice.withPool(POOL, [[WEB1, 2]]);

// Check front-door types without querying the fixture for live statistics.
function statisticsTypes(device: import("bigip-control").Device, syncDevice: sync.Device, view: View) {
  const result: Promise<Statistics> = device.statistics(view, "ltm/pool", { signal: AbortSignal.timeout(500) });
  const immediate: sync.Statistics = syncDevice.statistics(view, "ltm/pool", { timeout: 500 });
  const time: Date | null = immediate.samples[0].time;
  return [result, time];
}
function declaredTypes(device: import("bigip-control").Device, syncDevice: sync.Device, document: string) {
  const options = { owner: "payments", requestId: "shop" };
  const draft: import("bigip-control").Draft = device.workloads.declared(document, options);
  const immediate: sync.Draft = syncDevice.workloads.declared(document, options);
  return [draft, immediate];
}
function statisticsDrivers(https: Connection, syncHttps: sync.Connection) {
  const drivers: import("bigip-control").Drivers = {
    "east-a": [new TmctlDriver(Connection.shellOverRest(https)), new RestDriver(https)],
  };
  const syncDrivers: sync.Drivers = {
    "east-a": [new sync.TmctlDriver(sync.Connection.shellOverRest(syncHttps)), new sync.RestDriver(syncHttps)],
  };
  return [drivers, syncDrivers];
}

function composedDrivers(
  asyncConnection: Connection, syncConnection: sync.Connection,
  device: import("bigip-control").Device, syncDevice: sync.Device,
) {
  const rest = new RestDriver(asyncConnection);
  const tmsh = new TmshDriver(asyncConnection);
  const composed: import("bigip-control").Drivers = {
    east: new CachedDriver(new ListDriver([rest, tmsh], "ordered"), { maxAgeMilliseconds: 1_000 }),
  };
  const syncRest = new sync.RestDriver(syncConnection);
  const syncTmsh = new sync.TmshDriver(syncConnection);
  const blocking: sync.Drivers = {
    east: new sync.CachedDriver(new sync.ListDriver([syncRest, syncTmsh], "ordered"), { maxAgeMilliseconds: 1_000 }),
  };
  // @ts-expect-error An explicit composition only supports the ordered rule.
  void (() => new ListDriver([rest], "parallel"));
  // @ts-expect-error A kept load needs a per-call age limit.
  void (() => device.loadKept({ kind: "ltm/pool" }));
  // @ts-expect-error A driver tree has no raw REST route.
  void (() => new ListDriver([rest], "ordered").route("/mgmt/tm/ltm/pool"));
  const pending: Promise<View> = device.loadKept({ kind: "ltm/pool", maxAgeMilliseconds: 500 });
  const result: View = syncDevice.loadKept({ kind: "ltm/pool", maxAgeMilliseconds: 500, timeout: 500 });
  return { composed, blocking, pending, result };
}

{
  const drivers = { "east-a": new RestDriver(Connection.fixture(lab)) };
  await using adaptor = await Adaptor.open(drivers);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view: View = await device.load({ keys: [pool], signal: AbortSignal.timeout(10_000) });
  check(ratioOf(view.observation(pool)) === 2n, "the view has the ratio");
  await using tx = device.transaction({ requestId: "typed" });
  tx.set(pool, ["members", WEB1, "ratio"], 4n);
  const steps: readonly IrreversibleStep[] = tx.preview().irreversible;
  check(steps.length === 0, "a ratio has an inverse");
  const owners: readonly InPlaceOwner[] = tx.preview().inPlace;
  check(owners.length === 0, "a pool has no activation");
  const warnings: readonly PreviewWarning[] = tx.preview().warnings;
  check(warnings.length === 0, "a ratio has no warning");
  // @ts-expect-error A mode is copy or in-place.
  void (() => tx.activation(pool, "maybe"));
  tx.followCopies();
  const copy: PresentCopy | null = await device.presentCopy(pool);
  check(copy?.version === undefined, "a pool has no copy");
  tx.acceptIrreversible();
  const outcome: Outcome = await tx.commit();
  outcome.forbidIrreversible();
  const run: Run | null = tx.run;
  check(outcome.committed && run?.id === outcome.run?.id, "the outcome has the run");
  try {
    await outcome.revert();
  } catch (error) {
    if (error instanceof InDoubtError) console.error(error.run.id, error.operation?.attempt);
    else if (error instanceof RefusedError) console.error(error.step, error.native.messageId);
    else if (error instanceof InvalidError) console.error(error.target, error instanceof RangeError);
    else if (error instanceof BigipError && isRetryable(error)) {
      const after: number | null = error.retryAfterMs;
      const tries: readonly AttemptRecord[] = error.attempts;
      const device: DeviceRef | null = error.device;
      const operation: OperationRef | null = error.operation;
      console.error(error.code, after, tries.length, device?.authority, operation?.name, error.source, error.cause);
    } else throw error;
  }
  let refusedPending = false;
  try {
    // @ts-expect-error Pending is for converge, not for set.
    tx.set(pool, ["description"], new Pending("later"));
  } catch (error) {
    refusedPending = error instanceof TypeError;
  }
  check(refusedPending, "set refuses a pending value");
}

{
  const portal = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  const added: boolean = portal.addPortal("/P/portal");
  check(added, "the fixture adds a portal");
  await using adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(portal)) });
  const device = adaptor.device("east-a");
  const tx = device.transaction();
  tx.set(device.key("apm/policy/policy-item", "/P/portal_ent"), ["caption"], "Begin");
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 7);
  tx.setHoldLimitMs(120_000);
  await using prepared: Prepared = await tx.prepare();
  const preview: Preview = prepared.preview;
  const run: Run = prepared.run;
  check(preview.ready && (await run.status()).state === "prepared", "the run is prepared");
  const locks: number = portal.locks;
  check(locks === 6, "the prepared run holds its locks");
  const stopped: RunStatus = await prepared.stop();
  check(stopped.state === "stopped" && stopped.cause?.class === "cancelled" && portal.locks === 0, "a stop gives up the locks");
}

{
  const portal = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  portal.addPortal("/P/portal");
  using adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(portal)) });
  const device = adaptor.device("east-a");
  const tx = device.transaction();
  tx.set(device.key("apm/policy/policy-item", "/P/portal_ent"), ["caption"], "Begin");
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 7);
  tx.setHoldLimitMs(120_000);
  using prepared: sync.Prepared = tx.prepare({ timeout: 10_000 });
  const outcome: sync.Outcome = prepared.commit();
  check(outcome.committed && portal.ratio(POOL, WEB1) === 7n, "a commit sends the switch");
  refuses(() => prepared.stop(), "bigip.prepare.done");
}

{
  const fixture = sync.Connection.fixture(sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]));
  using adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(fixture) });
  const device = adaptor.device("east-a");
  using tx = device.transaction();
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 3);
  tx.forbidIrreversible();
  const outcome: sync.Outcome = tx.commit({ timeout: 10_000 });
  check(outcome.committed, "the sync entry commits");
  outcome.acceptIrreversible();
  const step: sync.IrreversibleStep | undefined = tx.preview().irreversible[0];
  check(step === undefined, "a ratio has an inverse");
  const copy: sync.PresentCopy | null = device.presentCopy(device.key("ltm/pool", POOL));
  check(copy === null, "a pool has no copy");
  const owner: sync.InPlaceOwner | undefined = tx.preview().inPlace[0];
  check(owner === undefined, "a pool has no activation");
  const warning: sync.PreviewWarning | undefined = tx.preview().warnings[0];
  check(warning === undefined, "a ratio has no warning");
  // @ts-expect-error The sync entry refuses an async exchange.
  const refused = new sync.RestDriver(sync.Connection.exchange({ send: async () => ({ status: 200 }) }));
  refuses(() => sync.Adaptor.open({ "east-a": refused }), "bigip.call.async-in-sync");
  void new SecretToken("probe");
}
{
  const ordered = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  const drivers = [new TmshDriver(Connection.fixture(ordered)), new RestDriver(Connection.fixture(ordered))];
  await using adaptor = await Adaptor.open({ "east-a": drivers });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view: View = await device.load({ keys: [pool] });
  const observed: ObservedObject | undefined = view.observation(pool);
  const source: string | undefined = observed?.sourceOf("members");
  const sources: ReadonlyMap<string, string> | undefined = observed?.sources;
  const values: readonly SourceValue[] | undefined = observed?.differences.get("members");
  const differences: readonly SourceDifference[] = view.differences();
  check(source === "tmsh" && sources?.size === 0 && values === undefined && differences.length === 0,
    "tmsh gives each field");
  await using tx = device.transaction();
  tx.set(pool, ["members", WEB1, "ratio"], 6);
  await tx.load();
  const groups: readonly OrderedGroup[] = tx.preview().groups;
  check(groups.length === 0, "tmsh carries the whole change");
  tx.acceptOrdered();
  const outcome: Outcome = await tx.commit();
  outcome.acceptOrdered();
  check(outcome.committed && ordered.ratio(POOL, WEB1) === 6n, "the list of drivers commits");
  using syncAdaptor = sync.Adaptor.open({ "east-a": [new sync.TmshDriver(sync.Connection.fixture(ordered))] });
  using syncTx = syncAdaptor.device("east-a").transaction();
  syncTx.acceptOrdered();
  const syncGroups: readonly sync.OrderedGroup[] = syncTx.preview().groups;
  check(syncGroups.length === 0, "a draft with no edit has no groups");
}
{
  const owned = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  await using adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(owned)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const review: View = await device.load({ keys: [pool] });
  const claims: readonly Claim[] = await device.adopt([pool], {
    owner: "shop", managed: ["members"], actor: "ops", approval: "CHG-1", expected: review,
  });
  const revision: bigint | null = claims[0].revision;
  const found: Claim | null = (await device.claims([pool]))[0];
  check(revision !== null && found !== null && found.equals(claims[0]), "the claim is in the journal");
  // @ts-expect-error An adoption has an actor and an approval.
  void (() => device.adopt([pool], { owner: "shop" }));
  await using other = device.transaction({ owner: "billing" });
  other.set(pool, ["members", WEB1, "ratio"], 5);
  await other.load();
  const blockers: readonly string[] = other.preview().blockers.map(blocker => blocker.code);
  check(blockers.join() === "bigip.ownership.other", "a claim of another owner is a blocker");
  const gone: readonly Claim[] = await device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" });
  check(gone[0].owner === "shop", "the claim ends");
  using syncAdaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(owned)) });
  const syncDevice = syncAdaptor.device("east-a");
  const syncClaims: readonly sync.Claim[] = syncDevice.adopt([syncDevice.key("ltm/pool", POOL)], {
    owner: "shop", actor: "ops", approval: "CHG-3", timeout: 10_000,
  });
  check(syncClaims[0].managed.length === 0, "the sync entry adopts the full object");
}
console.log("adaptor types: ok");
