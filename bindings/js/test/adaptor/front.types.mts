// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of the front door in both entries. `tsc` checks this file, and `node` runs it.

import {
  Adaptor, BigipError, FixtureDevice, InDoubtError, Pending, Profile, Providers, SecretToken, isRetryable,
  type Field, type IrreversibleStep, type ObservedObject, type Outcome, type Run, type Value, type View,
} from "../../index.mjs";
import * as sync from "../../sync/index.mjs";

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
{
  await using adaptor = await Adaptor.open({ "east-a": Profile.rest(lab) }, { providers: Providers.inMemory() });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view: View = await device.load({ keys: [pool], signal: AbortSignal.timeout(10_000) });
  check(ratioOf(view.get(pool)) === 2n, "the view has the ratio");
  await using tx = device.transaction({ requestId: "typed" });
  tx.set(pool, ["members", WEB1, "ratio"], 4n);
  const steps: readonly IrreversibleStep[] = tx.preview().irreversible;
  check(steps.length === 0, "a ratio has an inverse");
  tx.acceptIrreversible();
  const outcome: Outcome = await tx.commit();
  outcome.forbidIrreversible();
  const run: Run | null = tx.run;
  check(outcome.committed && run?.id === outcome.run?.id, "the outcome has the run");
  try {
    await outcome.revert();
  } catch (error) {
    if (error instanceof InDoubtError) console.error(error.run.id);
    else if (error instanceof BigipError && isRetryable(error)) console.error(error.code);
    else throw error;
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
  using adaptor = sync.Adaptor.open({ "east-a": sync.Profile.rest(sync.FixtureDevice.withPool(POOL, [[WEB1, 2]])) });
  const device = adaptor.device("east-a");
  using tx = device.transaction();
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 3);
  tx.forbidIrreversible();
  const outcome: sync.Outcome = tx.commit({ timeout: 10_000 });
  check(outcome.committed, "the sync entry commits");
  outcome.acceptIrreversible();
  const step: sync.IrreversibleStep | undefined = tx.preview().irreversible[0];
  check(step === undefined, "a ratio has an inverse");
  // @ts-expect-error The sync entry refuses an async driver.
  const refused = sync.Profile.rest({ send: async () => ({ status: 200 }) });
  refuses(() => sync.Adaptor.open({ "east-a": refused }), "bigip.call.async-in-sync");
  void new SecretToken("probe");
}
console.log("front types: ok");
