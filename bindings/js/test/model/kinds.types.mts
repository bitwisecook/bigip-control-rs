// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of the generated classes. `tsc` checks this file, and `node` runs it.

import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import * as sync from "bigip-control/sync";
import { Pool, PoolEdit, PoolMembers, PoolMembersEdit, Virtual } from "bigip-control/model/ltm";

function check(condition: boolean, message: string): void {
  if (!condition) throw new Error(message);
}

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";

const lab = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
{
  await using adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const key = Pool.keyOf(device, POOL);
  const view = await device.load({ keys: [key] });
  const observed = view.get(key);
  if (observed === undefined) throw new Error("no pool");
  const pool = new Pool(observed);
  const mode: string | null = pool.loadBalancingMode;
  const member: PoolMembers | undefined = pool.members.get(WEB1);
  const ratio: bigint | null | undefined = member?.ratio;
  const all: Map<string, Pool> = Pool.allIn(view);
  const kind: "ltm/pool" = Pool.KIND;
  check(mode === "round-robin" && ratio === 2n && all.size === 1 && kind === "ltm/pool", "typed reads");
  // @ts-expect-error a read class has no setter
  void (() => { pool.loadBalancingMode = "ratio-member"; });
  // @ts-expect-error a field that the catalogue does not have
  void (() => pool.loadBalancingMod);
  void (() => new Virtual(observed));

  const tx = device.transaction();
  const edit = new PoolEdit(tx, key);
  const part: PoolMembersEdit = edit.members.get(WEB1);
  part.ratio = 5;
  part.ratio = 6n;
  // The fixture device writes only members, so a pool field goes in a transaction without a commit.
  const other = new PoolEdit(device.transaction(), key);
  other.description = "checkout";
  other.clearDescription();
  // @ts-expect-error null is not a value: clear the field
  void (() => { edit.description = null; });
  // @ts-expect-error a ratio is an integer
  void (() => { part.ratio = "5"; });
  // @ts-expect-error a field that the catalogue does not have
  void (() => { edit.descripton = "typo"; });
  check((await tx.commit()).committed && lab.ratio(POOL, WEB1) === 6n, "typed edits");
}

{
  const syncLab = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  using adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(syncLab)) });
  const device = adaptor.device("east-a");
  const key = Pool.keyOf(device, POOL);
  const observed = device.load({ keys: [key] }).get(key);
  if (observed === undefined) throw new Error("no pool");
  const tx = device.transaction();
  new PoolEdit(tx, key).members.get(WEB1).ratio = 3;
  check(new Pool(observed).members.get(WEB1)?.ratio === 2n && tx.commit().committed, "the sync entry");
}
