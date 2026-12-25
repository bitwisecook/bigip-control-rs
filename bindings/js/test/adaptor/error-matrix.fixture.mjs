// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py. With the argument
// `sync`, it uses the sync entry.

import { createInterface } from "node:readline";

const entry = process.argv[2] === "sync" ? "bigip-control/sync" : "bigip-control";
const { Adaptor, BigipError, Connection, FixtureDevice, isRetryable, RestDriver } = await import(entry);

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";
const FAULTS = {
  "rest-transaction": ["PATCH", "/mgmt/tm/transaction/"],
  "rest-read": ["GET", "/mgmt/tm/ltm/pool"],
};

function shown(error) {
  if (!(error instanceof BigipError)) throw error;
  return [error.kind, error.class, error.code, error.delivery, error.retry, isRetryable(error)].join();
}

async function outcomeOf(work) {
  try {
    return (await work()).committed ? "committed" : "unchanged";
  } catch (error) {
    return shown(error);
  }
}

async function write(adaptor, lab) {
  const device = adaptor.device("east-a");
  const tx = device.transaction();
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 5);
  await tx.load();
  const out = { result: await outcomeOf(() => tx.commit()) };
  out.applied = lab.ratio(POOL, WEB1) === 5n;
  out.state = (await tx.run.status()).state;
  if (out.state === "in-doubt") {
    await adaptor.recover();
    const run = await adaptor.run(tx.run.id);
    out.recovered = await outcomeOf(() => run.outcome());
    out.recovered_state = (await run.status()).state;
  }
  return out;
}

async function read(adaptor) {
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  try {
    return { result: (await device.load({ keys: [pool] })).observation(pool).presence };
  } catch (error) {
    return { result: shown(error) };
  }
}

for await (const line of createInterface({ input: process.stdin })) {
  const [name, action, status, body] = line.split("\t");
  const route = name.split("/")[0];
  const [method, path] = FAULTS[route];
  const lab = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  let sends = 0;
  const send = request => {
    if (request.method !== method || !request.target.includes(path)) return lab.send(request);
    sends += 1;
    if (action === "apply") lab.send(request);
    if (status === "0") throw new Error("no reply");
    return { status: Number(status), headers: { "Content-Type": "application/json" }, body };
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange({ send })) });
  const fields = route === "rest-read" ? await read(adaptor) : await write(adaptor, lab);
  fields.sends = sends;
  console.log([name, ...Object.entries(fields).map(([field, value]) => `${field}=${value}`)].join("\t"));
  await adaptor.close();
}
