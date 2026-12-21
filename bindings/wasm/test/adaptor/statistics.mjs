// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers, SavedTmstat, useBrowserClock } = await import(moduleUrl);
const { readSavedStatistics } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();

const drivers = new NativeDrivers();
const config = readFileSync(new URL("../../../../fixtures/archive-objects.scf", import.meta.url));
drivers.addArchive("east", "east.scf", config);
const adaptor = NativeAdaptor.open(drivers);
drivers.free();
const device = adaptor.device("east");
const kind = "ltm/virtual";
const view = device.loadView(kind, [], "[]", false);
assert.deepEqual(JSON.parse(view.document()), JSON.parse(device.load(kind, [], "[]", false)));
device.free();
adaptor.free();

// Two synthetic TMM files from the tmstat driver's fixture writer. Each contains a
// virtual_server_stat table with name keys and unsigned sum counters. The large
// counter is split across the two files, and one name is absent from the view.
const segments = new SavedTmstat();
try {
  const segment = name => readFileSync(new URL(`fixtures/${name}`, import.meta.url));
  const statistic = `${kind}#clientside.pkts-in`;
  segments.addSegment("tmm1", segment("tmm1.seg"));
  assert.equal(readSavedStatistics(view, kind, segments).samples[0].values[statistic], 4_503_599_627_370_496n);

  const dirty = segment("tmm2.seg");
  dirty[0x20] = 1; // The tmstat header marks a write in progress here.
  assert.throws(() => segments.addSegment("dirty", dirty), error => JSON.parse(error).class === "stale");
  assert.throws(() => segments.addSegment("broken", Uint8Array.of(1)), error => JSON.parse(error).class === "invalid");
  segments.addSegment("tmm2", segment("tmm2.seg"));

  const facet = readSavedStatistics(view, kind, segments);
  assert.equal(facet.authority, "east");
  assert.equal(facet.samples.length, 1);
  assert.deepEqual(facet.samples[0].object, { kind, name: "/Tenant/App/checkout", parent: null });
  assert.equal(facet.samples[0].values[statistic], 9_007_199_254_740_993n);
  assert.equal(facet.samples[0].source, "tmstat");
  assert.equal(facet.samples[0].timeUnixNs, null);
  assert.equal(facet.samples[0].epoch, null);
  assert.deepEqual(facet.unjoined, [{ kind, keys: { name: "/Tenant/App/unseen" }, matches: [] }]);
  assert.deepEqual(facet.refused, []);
} finally {
  segments.free();
  view.free();
}
