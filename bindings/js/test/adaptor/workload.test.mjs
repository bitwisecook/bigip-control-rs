// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drafts of device.workloads, their status, and the recovery of a lost reply.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  Adaptor, BigipError, Connection, Draft, InDoubtError, InvalidError, Key, RestDriver, SecretToken, Transaction,
  defineWorkload,
} from "bigip-control";
import * as sync from "bigip-control/sync";
import { skip, POOL, WEB1, fixture, open, rejectsWith } from "./lab.mjs";

const shop = (mode = "ratio-member", owner = "payments") => defineWorkload({
  version: 1, application: "checkout", owner,
  components: { service: { kind: "ltm/pool", role: "edge", name: "/P/backend", spec: { "load-balancing-mode": mode } } },
});
const placement = { edge: "east-a" };

const id = "9ec8ded9-3d05-4822-92df-ae6b104a1854";
const token = new SecretToken("inputs", { version: "v1" });
const common = { owner: "payments", requestId: "change-1" };
const iapp = { ...common, name: "/P/shop", template: { name: "/P/web", generation: 5 }, parameters: token };
const block = { ...common, name: "shop", template: { id, generation: 5n }, inputs: token };
/** The arguments of each method that is not for a native document. */
const calls = {
  declared: [JSON.stringify({ partition: "P", name: "shop", resources: [] }), common],
  retireDeclared: ["/P/shop", common],
  createIapp: [iapp],
  reconfigureIapp: [iapp],
  retireIapp: [{ ...common, name: iapp.name }],
  createIappLx: [block],
  updateIappLx: [{ ...common, block: id, inputs: token }],
  setIappLx: [{ ...common, block: id, action: "activate" }],
};

test("a native document becomes a draft without the edits of a transaction", { skip }, async () => {
  const lab = fixture();
  const adaptor = await open(lab);
  const { workloads } = adaptor.device("east-a");
  const draft = workloads.native(shop(), { placement, requestId: "change-1" });
  assert.ok(draft instanceof Draft && !(draft instanceof Transaction));
  assert.equal(draft.set, undefined);
  assert.equal(draft.requestId, "change-1");
  await draft.load();
  const preview = draft.preview();
  assert.equal(preview.ready, true, JSON.stringify(preview.blockers));

  // YAML text is the same document.
  const yaml = ["version: 1", "application: checkout", "owner: payments", "components:", "  service:",
    "    kind: ltm/pool", "    role: edge", "    name: /P/backend", "    spec:",
    "      load-balancing-mode: ratio-member"].join("\n");
  const same = workloads.native(yaml, { placement, requestId: "change-1" });
  await same.load();
  assert.equal(same.preview().digest, preview.digest);

  const outcome = await draft.commit();
  assert.equal(outcome.committed, true);
  assert.equal(outcome.state, "committed");
  assert.equal(lab.commits, 1);
  assert.equal((await same.findRun()).id, outcome.run.id);

  // The device has the values already, so a new request sends nothing and owns nothing.
  const later = workloads.native(shop(), { placement, requestId: "change-2" });
  await later.load();
  const kept = await later.commit();
  assert.deepEqual([kept.state, kept.committed, kept.attempt], ["satisfied", false, null]);
  assert.equal((await kept.run.status()).state, "satisfied");
  await assert.rejects(kept.revert(), { code: "bigip.revert.not-owned" });
  assert.equal(lab.commits, 1);

  // The stored form gives a draft too.
  const restored = adaptor.device("east-a").restore(same.stored());
  assert.ok(restored instanceof Draft && !(restored instanceof Transaction));
  assert.ok(adaptor.device("east-a").transaction() instanceof Transaction);
  await adaptor.close();
});

test("the core refuses a document that is not correct", { skip }, async () => {
  const adaptor = await open(fixture());
  const { workloads } = adaptor.device("east-a");
  const refused = error => error instanceof InvalidError;
  assert.throws(() => workloads.native("version: 1", { placement, requestId: "a" }), refused);
  assert.throws(() => workloads.native({ ...shop(), extra: 1 }, { placement, requestId: "a" }), refused);
  assert.throws(() => workloads.native(shop(), { placement: { edge: "west-a" }, requestId: "a" }),
    { code: "bigip.preview.path" });
  assert.throws(() => workloads.native(shop(), { placement: {}, requestId: "a" }), refused);
  await adaptor.close();
});

test("AS3 drafting is local and comparison uses the native route", { skip }, async () => {
  const declaration = JSON.stringify({ class: "ADC", schemaVersion: "3.50.0", Shop: {
    class: "Tenant", Web: { class: "Application", template: "generic" },
  } });
  const options = { ...common, tenant: "Shop" };
  const lab = fixture();
  const adaptor = await open(lab);
  const { workloads } = adaptor.device("east-a");
  const draft = workloads.as3(declaration, options);
  assert.equal(draft.requestId, common.requestId);
  assert.equal(draft.run, null);
  assert.equal(draft.preview().ready, false);
  assert.throws(() => workloads.as3(declaration, { ...options, tenant: "Other" }), { code: "bigip.preview.path" });
  await assert.rejects(draft.compare(), BigipError);
  assert.equal(draft.run, null);
  assert.equal(lab.writes, 0);
  await adaptor.close();

  const syncLab = fixture();
  const control = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(syncLab)) });
  try {
    const syncDraft = control.device("east-a").workloads.as3(declaration, options);
    try {
      assert.throws(() => syncDraft.compare(), BigipError);
      assert.equal(syncDraft.run, null);
      assert.equal(syncLab.writes, 0);
    } finally {
      syncDraft.close();
    }
  } finally {
    control.close();
  }
});

test("AS3 compares exactly one tenant and leaves both native drafts unadmitted", { skip }, async () => {
  const tenant = "Shop";
  const route = "/mgmt/shared/appsvcs/declare/Shop";
  const declaration = { class: "ADC", schemaVersion: "3.50.0", Shop: {
    class: "Tenant", App: { class: "Application", template: "generic",
      web: { class: "Pool", members: [{ servicePort: 80, serverAddresses: ["192.0.2.11"] }] } },
  } };
  const options = { ...common, tenant };
  for (const binding of [{ Adaptor, RestDriver, Connection }, sync]) {
    const lab = fixture();
    const compared = [];
    let fixtureFailure;
    const reply = (status, document) => ({
      status, headers: { "content-type": "application/json" }, body: JSON.stringify(document),
    });
    const dispatch = request => {
      const { method, target } = request;
      if (method === "POST") {
        assert.equal(target, route);
        const body = JSON.parse(new TextDecoder().decode(request.body));
        assert.equal(body.action, "dry-run");
        assert.deepEqual(body.declaration.Shop, {
          ...declaration.Shop, controls: { class: "Controls", traceResponse: true },
        });
        compared.push(body.action);
        return reply(200, {
          results: [{ code: 200, message: "success", dryRun: true, tenant }],
          traces: { ShopDiff: [{ kind: "N", path: ["/Shop/App/web"], command: "ltm pool" }] },
        });
      }
      assert.equal(method, "GET", target);
      if (target === "/mgmt/shared/appsvcs/info") {
        return reply(200, { version: "3.56.0", release: "10", schemaCurrent: "3.56.0", schemaMinimum: "3.0.0" });
      }
      if (target === route + "?showHash=true") {
        return reply(404, { code: 404, message: "declaration in specified path not found" });
      }
      if (target === "/mgmt/tm/auth/partition/Shop") {
        return reply(404, { code: 404, message: "01020036:3: The requested folder (/Shop) was not found." });
      }
      return lab.send(request);
    };
    const adaptor = await binding.Adaptor.open({
      "east-a": new binding.RestDriver(binding.Connection.exchange(request => {
        try {
          return dispatch(request);
        } catch (error) {
          fixtureFailure = error;
          throw error;
        }
      })),
    });
    try {
      const draft = adaptor.device("east-a").workloads.as3(JSON.stringify(declaration), options);
      try {
        assert.deepEqual(compared, []);
        assert.equal(draft.run, null);
        try {
          await draft.compare();
        } catch (error) {
          throw fixtureFailure ?? error;
        }
        assert.deepEqual(compared, ["dry-run"]);
        assert.equal(draft.run, null);
        const [unit] = draft.preview().units;
        assert.deepEqual(unit.footprint, ["/Shop", "/Shop/App/web"]);
        assert.equal(unit.key.name, "/Shop");
        const [operation] = unit.operations;
        const { review } = JSON.parse(operation.change.set.text);
        assert.deepEqual(review.changes, [
          { effect: "create", kind: "ltm pool", path: "/Shop/App/web", properties: [] },
        ]);
        assert.equal(lab.writes, 0);
      } finally {
        await draft.close();
      }
    } finally {
      await adaptor.close();
    }
  }
});

test("the status names the unknown and the absent", { skip }, async () => {
  const document = defineWorkload({
    version: 1, application: "checkout", owner: "payments",
    components: {
      old: { kind: "ltm/pool", role: "edge", name: POOL, spec: { "load-balancing-mode": "ratio-member" } },
      new: { kind: "ltm/pool", role: "edge", name: "/P/new", spec: { "load-balancing-mode": "ratio-member" } },
    },
  });
  const lab = fixture();
  const adaptor = await open(lab);
  const { workloads } = adaptor.device("east-a");
  const list = await workloads.status(document, { placement });
  assert.ok(list.every(status => Key.isKey(status.key) && Object.isFrozen(status)));
  const states = new Map(list.map(status => [status.key.name, [status.state, status.noStatus]]));
  assert.deepEqual(states.get(POOL), ["unknown", "not-reported"]);
  assert.deepEqual(states.get("/P/new"), ["absent", null]);
  await rejectsWith(workloads.status(document, { placement: { edge: "other" } }), "bigip.preview.path");
  await rejectsWith(workloads.status(document), "bigip.call.option");
  await rejectsWith(workloads.status(document, { placement, requestId: "a" }), "bigip.call.option");
  await assert.rejects(workloads.status(document, { placement, signal: AbortSignal.abort(new Error("stop")) }),
    { message: "stop" });
  assert.equal(lab.writes, 0);
  await adaptor.close();

  const local = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(lab)) });
  assert.deepEqual(local.device("east-a").workloads.status(document, { placement, timeout: 10_000 })
    .map(status => status.state), list.map(status => status.state));
  local.close();
});

test("each kind of workload gives a draft with its request ID", { skip }, async () => {
  const adaptor = await open(fixture());
  const { workloads } = adaptor.device("east-a");
  for (const [name, args] of Object.entries(calls)) {
    const draft = workloads[name](...args);
    assert.ok(draft instanceof Draft && !(draft instanceof Transaction), name);
    assert.equal(draft.requestId, "change-1", name);
    assert.equal(JSON.stringify(draft.stored()).includes("payments"), true, name);
    await draft.close();
    // The request ID and the owner are necessary, and an unknown name is an error.
    const [last] = args.slice(-1);
    const call = change => () => workloads[name](...args.slice(0, -1), { ...last, ...change });
    for (const change of [{ requestId: undefined }, { requestId: null }, { owner: undefined }, { requestID: "a" }]) {
      assert.throws(call(change), { code: "bigip.call.option" }, `${name} ${Object.keys(change)}`);
    }
  }
  await workloads.createIappLx({ ...block, template: { id, generation: 2n ** 63n } }).close();
  assert.throws(() => workloads.createIapp({ ...iapp, parameters: "text" }), TypeError);
  assert.throws(() => workloads.createIapp({ ...iapp, template: { name: "/P/web", generation: -1 } }), RangeError);
  assert.throws(() => workloads.createIapp({ ...iapp, template: { path: "/P/web", generation: 5 } }),
    { code: "bigip.call.option" });
  assert.throws(() => workloads.setIappLx({ ...common, block: id, action: "pause" }), InvalidError);
  await adaptor.close();
});

test("a new adaptor on the same journal finds the run of a workload after a lost reply", { skip }, async () => {
  const directory = await mkdtemp(join(tmpdir(), "bigip-workload-"));
  try {
    const lab = fixture();
    let lose = true;
    const drivers = { "east-a": new RestDriver(Connection.exchange(request => {
      const answer = lab.send(request);
      if (lose && request.method === "PATCH" && request.target.startsWith("/mgmt/tm/transaction/")) {
        lose = false;
        throw new Error("the connection closed");
      }
      return answer;
    })) };
    const start = () => Adaptor.open(drivers, { journal: directory });
    const draft = (adaptor, document = shop()) =>
      adaptor.device("east-a").workloads.native(document, { placement, requestId: "change-1" });

    const first = await start();
    let id;
    await assert.rejects(draft(first).commit(), error => {
      assert.ok(error instanceof InDoubtError, String(error));
      id = error.run.id;
      return true;
    });
    await first.close();

    const second = await start();
    await using_(draft(second), async again => {
      const run = await again.findRun();
      assert.equal(run.id, id);
      assert.equal((await run.outcome()).committed, true);
    });
    assert.equal(lab.commits, 1);
    await rejectsWith(draft(second, shop("least-connections-member")).findRun(), "bigip.request.reused");
    await rejectsWith(draft(second, shop("ratio-member", "platform")).findRun(), "bigip.request.reused");
    assert.equal(lab.ratio(POOL, WEB1), 2n);
    await second.close();
  } finally {
    await rm(directory, { recursive: true });
  }
});

/** A device that has what `name` needs, and that loses the reply of each write. It counts the writes. */
function losing(name) {
  const creates = name === "declared" || name.startsWith("create");
  const inputs = [{ id: "token", type: "STRING", value: "old" }];
  const processor = { link: "https://localhost/mgmt/shared/iapp/processors/shop" };
  const version = { Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" } };
  const bodies = {
    "/mgmt/tm/sys/version": { entries: { version: { nestedStats: { entries: version } } } },
    "/mgmt/tm/cm/device": { items: [{ selfDevice: true, machineId: "fixture" }] },
    "/mgmt/tm/sys/folder/~P": { fullPath: "/P" },
    "/mgmt/tm/sys/application/template/~P~web": {
      fullPath: "/P/web", generation: 5, prerequisiteErrors: "", actions: [{ name: "definition", implementation: "x" }],
    },
    "/mgmt/shared/iapp/blocks": { totalItems: 0, items: [] },
    [`/mgmt/shared/iapp/blocks/${id}`]: {
      id, name: "shop", generation: 5, state: creates ? "TEMPLATE" : "UNBOUND", inputProperties: inputs,
      configurationProcessorReference: processor,
    },
    "/mgmt/shared/declarative/app-service": creates ? [] : [{ name: "shop", partition: "P" }],
    ...!creates && {
      "/mgmt/shared/declarative/app-service/~P~shop": { name: "/P/shop", resources: [] },
      "/mgmt/tm/sys/application/service/~P~shop.app~shop": {
        fullPath: "/P/shop.app/shop", generation: 5, template: "/P/web", strictUpdates: "enabled",
      },
    },
  };
  const device = {
    writes: 0,
    verifiesTls: true,
    send({ method, target }) {
      if (method !== "GET") {
        device.writes += 1;
        throw new Error("the connection closed");
      }
      const body = bodies[target.split("?")[0]];
      const headers = { "Content-Type": "application/json" };
      return { status: body ? 200 : 404, headers, body: JSON.stringify(body ?? { code: 404 }) };
    },
  };
  return device;
}

test("a new adaptor on the same journal finds the run of each kind of workload, and sends nothing again", { skip }, async t => {
  for (const [name, args] of Object.entries(calls)) {
    await t.test(name, async () => {
      const directory = await mkdtemp(join(tmpdir(), "bigip-workload-"));
      try {
        const device = losing(name);
        let secrets = 0;
        const start = () => Adaptor.open({ "east-a": new RestDriver(Connection.exchange(device)) }, { journal: directory, secrets: () => {
            secrets += 1;
            return name.endsWith("Lx") ? '{"token":"new"}' : '{"variables":[{"name":"token","value":"new"}]}';
          } });
        const first = await start();
        const draft = first.device("east-a").workloads[name](...args);
        assert.equal(await draft.findRun(), null);
        await draft.load();
        assert.deepEqual(draft.preview().blockers, []);
        if (draft.preview().irreversible.length > 0) draft.acceptIrreversible();
        const run = await draft.submit();
        const lost = await run.outcome().then(() => assert.fail("the reply was lost"), error => error);
        assert.equal(device.writes, 1, String(lost));
        await first.close();

        const resolved = secrets;
        const second = await start();
        const { workloads } = second.device("east-a");
        assert.equal((await workloads[name](...args).findRun()).id, run.id);
        const other = [...args.slice(0, -1), { ...args.at(-1), owner: "platform" }];
        await rejectsWith(workloads[name](...other).findRun(), "bigip.request.reused");
        assert.equal(device.writes, 1);
        assert.equal(secrets, resolved);
        await second.close();
      } finally {
        await rm(directory, { recursive: true });
      }
    });
  }
});

/** `await using`, which Node.js 22 does not have. */
async function using_(draft, body) {
  try {
    await body(draft);
  } finally {
    await draft[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  }
}
