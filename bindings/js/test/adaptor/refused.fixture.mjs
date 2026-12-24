// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py and --expose-gc.

import assert from "node:assert/strict";
import { setImmediate as turn } from "node:timers/promises";
import { Adaptor, Connection, Providers, RestDriver } from "../../index.mjs";
import { Adaptor as SyncAdaptor } from "../../sync/index.mjs";

async function open(Form) {
  const exchange = { send: () => ({ status: 500, headers: {}, body: "" }) };
  const resolver = { resolve: () => null };
  const credentials = () => null;
  try {
    const adaptor = await Form.open({ "east-a": new RestDriver(Connection.exchange(exchange)) },
      { providers: Providers.inMemory().secrets(resolver).credentials(credentials) });
    adaptor.close?.();
    // The binding goes on without a refused credentials function, and a login then fails.
    assert.equal(process.env.BIGIP_TEST_REFUSE, "credentials");
  } catch (error) {
    if (error instanceof assert.AssertionError) throw error;
    assert.match(error.message, /the library refused the (exchange|resolver)/);
  }
  return Object.entries({ exchange, resolver, credentials }).map(([name, object]) => [name, new WeakRef(object)]);
}

for (const Form of [Adaptor, SyncAdaptor]) {
  const objects = await open(Form);
  const held = () => objects.filter(([, object]) => object.deref() !== undefined).map(([name]) => name);
  for (let i = 0; i < 200 && held().length > 0; ++i) {
    // deref() keeps its object until the end of the job.
    await turn();
    globalThis.gc();
  }
  assert.deepEqual(held(), []);
}
console.log("released");
