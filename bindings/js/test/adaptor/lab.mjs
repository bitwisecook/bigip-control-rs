// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The fixture device and the helpers of the tests of the adaptor with Promises. These tests have the same cases as
// the tests of the C binding in bindings/c/tests/adaptor.

import assert from "node:assert/strict";
import { Adaptor, BigipError, Connection, FixtureDevice, RestDriver } from "bigip-control";

// The adaptor needs the native module, which tools/node_binding.py builds.
export let skip = false;
try {
  FixtureDevice.withPool("/P/x", [["/P/y:80", 1]]);
} catch (error) {
  // After the native build, a missing module is a failure, not a skip.
  if (process.env.BIGIP_NATIVE_REQUIRED === "1") throw error;
  skip = `no native module: ${error.message}`;
}

export const POOL = "/P/checkout";
export const WEB1 = "/P/web1:8443";
export const WEB2 = "/P/web2:8443";

export const fixture = () => FixtureDevice.withPool(POOL, [[WEB1, 2], [WEB2, 1]]);
export const open = lab => Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });

export function setRatio(tx, pool, member, value) { tx.set(pool, ["members", member, "ratio"], value); }

export async function rejectsWith(promise, code) {
  await assert.rejects(promise, error => {
    assert.ok(error instanceof BigipError, `not a BigipError: ${error}`);
    assert.equal(error.code, code, error.message);
    return true;
  });
}

/** Whether a request asks for the folder that AS3 makes. A device without AS3 answers 404. */
export const asksForAs3 = ({ target }) => target.split("?")[0] === "/mgmt/tm/sys/folder/~Common~appsvcs";
