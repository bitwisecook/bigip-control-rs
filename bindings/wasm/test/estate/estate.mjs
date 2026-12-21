// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, exampleUrl, estatePath, releasePath] = process.argv.slice(2);
const { initSync, invoke } = await import(moduleUrl);
const { createBrowserClient, BrowserBindingError } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const { planRelease, runEstate } = await import(exampleUrl);
const document = path => JSON.parse(readFileSync(path, "utf8"));
const fixture = document(estatePath);
const client = createBrowserClient(invoke);

const preview = await runEstate(fixture);
assert.equal(preview.check.ready, true);
assert.equal(preview.preview.steps.at(-1).id.path.name, "checkout.example.net");
assert.equal(preview.preview.steps.at(-1).requires[0].path.folder.path, "/Common");

const deployed = (await runEstate(fixture, "deploy")).outcome;
assert.equal(deployed.mode, "complete");
assert.equal(deployed.writes.at(-1).object.kind, "gtm/wideip/a");

const rolledBack = (await runEstate(fixture, "rollback")).outcome;
assert.equal(rolledBack.mode, "rolled_back");
assert.deepEqual(rolledBack.pending, []);
const applied = rolledBack.writes.filter(write => write.applied && !write.restoring);
const restored = rolledBack.writes.filter(write => write.restoring);
assert.deepEqual(restored.map(write => write.object), applied.reverse().map(write => write.object));
assert.ok(rolledBack.observed.every(value => value.observation.state === "versioned_absent"));

const target = { observed: fixture.observed };
const estate = client.estate(fixture.manifest, target);
target.drivers = {};
assert.ok(estate.check().ready);
assert.throws(() => client.estate(fixture.manifest, target), /offline fixture/);

const release = document(releasePath);
const plan = await planRelease(release);
const [canary, promotion] = plan.stages;
assert.deepEqual([...canary.allocations.keys()], ["east"]);
assert.deepEqual(canary.allocations.get("east").after.map(entry => entry.basisPoints), [9500, 500]);
assert.equal(canary.allocations.get("east").after.at(-1).target.path.name, "checkout-green");
assert.equal(promotion.promotion, true);
assert.deepEqual([...promotion.allocations.values()].map(value => value.after.at(-1).basisPoints), [10_000, 10_000]);

release.rollout.stages[0].west = 0;
await assert.rejects(planRelease(release), error =>
  error instanceof BrowserBindingError && error.code === "bigip.protocol.invalid-request");
console.log("Browser estate preview, deployment, compensation and canary planning verified");
