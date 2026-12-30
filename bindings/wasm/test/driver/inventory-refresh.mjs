// SPDX-License-Identifier: MIT

function check(condition, message) {
  if (!condition) throw new Error(message);
}

async function rejects(run, expected) {
  try {
    await run();
  } catch (error) {
    check(error === expected || error?.code === expected, `expected ${expected}, got ${error?.code ?? error}`);
    return error;
  }
  throw new Error(`expected rejection ${expected}`);
}

export async function exercise(NativeInventorySet, BrowserInventorySet, inventoryRows, searchInventory, makeDriver) {
  const origin = "https://management.example:9443";
  const member = { member: "machineId:lab", version: "21.1.0.4", build: "0.0.5" };
  const credentials = { token: "fixture-token" };
  const pool = { authority: "site", kind: "ltm/pool", partition: "Common", fields: ["description"], pageSize: 1 };
  const listener = { ...pool, kind: "ltm/virtual", fields: ["default-pool"] };
  const reads = [];
  const originalFetch = globalThis.fetch;
  let generation = "9007199254740993";
  let description = "backend";
  let scenario = "ok";
  let memberChecks = 0;
  let holdPool;
  const resources = [];
  const keep = resource => {
    resources.push(resource);
    return resource;
  };

  globalThis.fetch = async (target, options) => {
    check(target.origin === origin, "origin was not pinned");
    check(options.method === "GET" && options.body === undefined, "expected a bodyless GET");
    check(options.headers.get("X-F5-Auth-Token") === credentials.token, "authentication header lost");
    check(options.credentials === "omit" && options.redirect === "error" && options.cache === "no-store",
      "browser fetch scope was not confined");
    const path = target.pathname;
    reads.push(path);
    let status = 200;
    let body;
    switch (path) {
      case "/mgmt/tm/cm/device":
        memberChecks++;
        body = JSON.stringify({ items: [{ selfDevice: true,
          machineId: scenario === "mismatch" || (scenario === "changed-after" && memberChecks === 2) ? "other" : "lab",
        }] });
        break;
      case "/mgmt/tm/sys/version":
        body = JSON.stringify({ entries: { v: { nestedStats: { entries: {
          Version: { description: member.version }, Build: { description: member.build },
        } } } } });
        break;
      case "/mgmt/tm/ltm/pool": {
        check(target.searchParams.get("$filter") === "partition eq Common", "partition lost");
        check(target.searchParams.get("$select").includes("description"), "projection lost");
        check(target.searchParams.get("$top") === "1", "page size lost");
        const offset = target.searchParams.get("$skip");
        check(offset === "0" || offset === "1", "unexpected page offset");
        if (holdPool) await holdPool(options.signal);
        const name = offset === "0" ? "back" : "later";
        const row = `{"name":"${name}","fullPath":"/Common/${name}","partition":"Common","generation":${generation},"description":"${description}"}`;
        body = `{"kind":"tm:ltm:pool:poolcollectionstate","totalItems":2,"items":[${row}]}`;
        if (scenario === "oversized") body = "x".repeat(2 * 1024 * 1024 + 1);
        break;
      }
      case "/mgmt/tm/ltm/virtual":
        body = '{"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":1,"items":['
          + '{"name":"front","fullPath":"/Common/front","partition":"Common","generation":7,"pool":"/Common/back"}]}';
        if (scenario === "refused") { status = 403; body = '{"message":"fixture remote body"}'; }
        break;
      default: throw new Error(`unexpected path ${path}`);
    }
    const response = new Response(body, { status });
    Object.defineProperty(response, "url", { value: scenario === "redirect" ? origin + "/elsewhere" : target.href });
    return response;
  };

  try {
    const driver = makeDriver?.(origin, member);
    const open = (plan, options = credentials) => driver
      ? driver.inventorySet(plan, NativeInventorySet, options)
      : BrowserInventorySet.open(NativeInventorySet, origin, member, plan, options);
    await rejects(() => open([pool, pool]), "bigip.inventory.scope");
    await rejects(() => open([pool, { ...listener, authority: "other" }]), "bigip.inventory.authority");
    check(reads.length === 0, "invalid initial plans reached management");
    const set = await open([pool, listener]);
    try {
      const first = keep(set.snapshot());
      const before = keep(first.scan(pool.kind, pool.partition));
      const firstPage = keep(before.page(1));
      const cursor = keep(firstPage.next());
      check(inventoryRows(firstPage)[0].revision === 9007199254740993n, "initial generation lost precision");
      const time = set.projection(listener).readAtMilliseconds;
      reads.length = 0;
      await set.refresh([]);
      await rejects(() => set.refresh([{ kind: pool.kind, partition: "Other" }]), "bigip.inventory.scope");
      check(reads.length === 0, "empty or unplanned refresh touched the device");
      generation = "9007199254740994";
      description = "refreshed";
      await set.refresh([pool, pool]);
      check(reads.join(",") === ["/mgmt/tm/sys/version", "/mgmt/tm/cm/device", "/mgmt/tm/ltm/pool",
        "/mgmt/tm/ltm/pool", "/mgmt/tm/sys/version", "/mgmt/tm/cm/device"].join(","), "wrong scoped read order");
      check(set.projection(listener).readAtMilliseconds === time, "untouched capture was replaced");
      const second = keep(set.snapshot());
      const after = keep(second.scan(pool.kind, pool.partition));
      check(!before.sharesRevision(after), "refresh did not advance revision");
      check(set.projection(pool).observations[0].revision === 9007199254740994n, "wrong refreshed generation");

      const requestsBeforeSearch = reads.length;
      const refreshedPool = {
        kind: pool.kind, partition: pool.partition,
        criteria: [{ type: "name", text: "bck", maxEdits: 1 }, {
          type: "field", field: "description", test: { match: "equals", value: { type: "text", value: "refreshed" } },
        }],
      };
      const previousMatch = keep(searchInventory(first, refreshedPool));
      const currentMatch = keep(searchInventory(second, refreshedPool));
      const previousPage = keep(previousMatch.page(1));
      const currentPage = keep(currentMatch.page(1));
      check(inventoryRows(previousPage).length === 0, "search on the old snapshot saw a refreshed field");
      check(inventoryRows(currentPage)[0]?.revision === 9007199254740994n, "search did not see the refreshed generation");
      check(!previousMatch.sharesRevision(currentMatch), "searches shared revisions across a refresh");
      check(reads.length === requestsBeforeSearch, "snapshot search reached management");


      generation = "9007199254740995";
      scenario = "refused";
      const denied = await rejects(() => set.refresh([pool, listener]), "bigip.rest.403");
      check(!JSON.stringify(denied).includes("fixture remote body"), "native error leaked its body");
      check(set.projection(pool).observations[0].revision === 9007199254740994n, "partial batch was published");
      scenario = "mismatch";
      await rejects(() => set.refresh([pool]), "bigip.device.identity-changed");
      scenario = "changed-after";
      memberChecks = 0;
      await rejects(() => set.refresh([pool]), "bigip.device.identity-changed");
      check(memberChecks === 2 && set.projection(pool).observations[0].revision === 9007199254740994n,
        "changed member after the pages was accepted");
      scenario = "oversized";
      await rejects(() => set.refresh([pool]), "bigip.transport.failed");
      scenario = "redirect";
      await rejects(() => set.refresh([pool]), "bigip.transport.failed");
      scenario = "ok";

      const abort = new AbortController();
      const reason = new Error("cancel pending inventory");
      const entered = new Promise(ready => {
        holdPool = signal => new Promise((resolve, reject) => {
          check(signal === abort.signal, "abort signal was not forwarded");
          signal.addEventListener("abort", () => reject(signal.reason), { once: true });
          ready();
        });
      });
      const pending = set.refresh([pool], { signal: abort.signal });
      await entered;
      check(set.projection(pool).observations[0].revision === 9007199254740994n, "reader saw an uncommitted revision");
      await rejects(() => set.refresh([pool]), "bigip.inventory.busy");
      abort.abort(reason);
      await rejects(() => pending, reason);
      holdPool = undefined;
      check(set.projection(pool).observations[0].revision === 9007199254740994n, "cancelled batch published");

      set.close();
      const secondPage = keep(before.continuePage(1, cursor));
      check(inventoryRows(secondPage)[0].revision === 9007199254740993n, "old continuation lost its revision");
      await rejects(() => set.refresh([pool]), "bigip.inventory.closed");
    } finally { set.close(); }
  } finally {
    for (const resource of resources.reverse()) resource.free();
    globalThis.fetch = originalFetch;
  }
}

if (typeof process !== "undefined" && process.argv[2] && process.argv[3]) {
  const { readFileSync } = await import("node:fs");
  const [moduleUrl, browserUrl] = process.argv.slice(2);
  const { initSync, lookupConnections, NativeInventorySet } = await import(moduleUrl);
  const { BrowserInventorySet, BrowserRestDriver, inventoryRows, searchInventory } = await import(browserUrl);
  initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
  await exercise(NativeInventorySet, BrowserInventorySet, inventoryRows, searchInventory);
  await exercise(NativeInventorySet, BrowserInventorySet, inventoryRows, searchInventory,
    (origin, member) => new BrowserRestDriver(origin, member, lookupConnections));
  console.log("WASM browser scoped inventory refresh passed through both entry points");
}
