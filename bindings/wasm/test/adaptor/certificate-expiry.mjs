// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers, NativeFixture, NativeProjectedSnapshot, useBrowserClock } = await import(moduleUrl);
const { certificateExpiryInventory } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();

const kind = "sys/file/ssl-cert";

function withDevice(addDriver, body) {
  const drivers = new NativeDrivers();
  try {
    addDriver(drivers);
    const adaptor = NativeAdaptor.open(drivers);
    try {
      const device = adaptor.device("saved");
      try {
        return body(device);
      } finally {
        device.free();
      }
    } finally {
      adaptor.free();
    }
  } finally {
    drivers.free();
  }
}

function project(device, whole, partial) {
  const view = device.loadView(kind, [], "[]", whole, partial);
  try {
    return certificateExpiryInventory(view);
  } finally {
    view.free();
  }
}

function report(scf, whole) {
  return withDevice(
    drivers => drivers.addArchive("saved", "fixture.scf", new TextEncoder().encode(scf), "scf"),
    device => project(device, whole, true));
}

const header = "#TMSH-VERSION: 21.1.0\n";
const inventory = report(header + `
sys file ssl-cert /Fixture/early.crt {
    expiration-date -1
}
sys file ssl-cert /Fixture/future.crt {
    expiration-date 9007199254740993
}
sys file ssl-cert /Fixture/unread.crt {
    revision 1
}
`, false);
assert.equal(inventory.authority, "saved");
assert.equal(inventory.complete, false);
assert.equal(inventory.refusal, null);
assert.equal(inventory.readAtUnixNs, null);
assert.equal(Object.isFrozen(inventory), true);
assert.equal(Object.isFrozen(inventory.files), true);
assert.deepEqual(inventory.files.map(file => file.key.name),
  ["/Fixture/early.crt", "/Fixture/future.crt", "/Fixture/unread.crt"]);
assert.equal(inventory.files[0].state, "expires");
assert.equal(inventory.files[0].expiresUnixNs, -1_000_000_000n);
assert.equal(inventory.files[1].state, "expires");
assert.equal(inventory.files[1].expiresUnixNs, 9_007_199_254_740_993_000_000_000n);
assert.equal(inventory.files[2].state, "unread");

const empty = report(header + `
ltm pool /Common/unrelated {
    description "fixture"
}
`, true);
assert.equal(empty.complete, false);
assert.deepEqual(empty.files, []);
assert.equal(empty.refusal, null);
const fixture = NativeFixture.withPool("/Fixture/pool", "[]");
try {
  withDevice(drivers => drivers.addFixture("saved", fixture), device => {
    assert.throws(() => project(device, true), error => JSON.parse(error).class === "refused");
    const refused = project(device, true, true);
    assert.equal(refused.complete, false);
    assert.deepEqual(refused.files, []);
    assert.equal(typeof refused.readAtUnixNs, "bigint");
    assert.equal(refused.refusal.class, "refused");
    assert.equal(refused.refusal.code, "bigip.rest.400");
    assert.equal(Object.isFrozen(refused.refusal), true);
  });
} finally {
  fixture.free();
}
const projected = NativeProjectedSnapshot.fromDocuments([JSON.stringify({
  authority: "edge", member: "machineId:lab", version: "21.1.0.4", build: "0.0.3", read_at_ms: 123,
  observations: [{
    key: { kind, name: "/Common/pinned.crt" }, source: "rest", presence: "present", revision: "21",
    fields: { "expiration-date": { state: "known", value: { type: "integer", value: "9007199254740993" } } },
    parts: [],
  }],
})]);
let copied;
try {
  copied = certificateExpiryInventory(projected);
} finally {
  projected.free();
}
assert.equal(copied.complete, false);
assert.equal(copied.readAtUnixNs, 123_000_000n);
assert.deepEqual(copied.files.map(file => [file.key.name, file.expiresUnixNs]),
  [["/Common/pinned.crt", 9_007_199_254_740_993_000_000_000n]]);
console.log("Wasm certificate expiry inventory passed");
