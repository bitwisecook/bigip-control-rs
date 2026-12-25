// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The deployment of an AS3 tenant and of a FAST application, up to the check of the versions.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  Adaptor, Connection, Draft, FastApplication, InvalidError, Key, RestDriver, UnsupportedError,
} from "bigip-control";
import { parse } from "bigip-control/document/as3";
import * as sync from "bigip-control/sync";
import { skip } from "./lab.mjs";

const read = name => readFileSync(new URL(`../../../../fixtures/as3-deployment/${name}`, import.meta.url), "utf8");

/** Each line has the method, the path, the status and the body of a reply. */
const replies = new Map(read("replies.tsv").trimEnd().split("\n").map(line => {
  const [method, path, status, ...body] = line.split("\t");
  return [`${method} ${path}`, {
    status: Number(status), headers: { "content-type": "application/json" }, body: body.join("\t"),
  }];
}));
const exchange = ({ method, target }) => replies.get(`${method} ${target.split("?")[0]}`) ?? { status: 404 };

const declaration = read("declaration.json");
const request = read("render.json");
const options = { owner: "payments", requestId: "change-1" };

function showsTheObjects(draft, preview) {
  const [review, ...others] = draft.tenantReviews;
  assert.equal(others.length, 0);
  assert.deepEqual([review.tenant, review.version, review.lockKey, review.drift], ["Shop", "3.56.0-10", null, []]);
  const [change, ...more] = review.changes;
  assert.equal(more.length, 0);
  assert.ok(Key.isKey(change.key) && Object.isFrozen(change) && Object.isFrozen(review));
  assert.deepEqual([change.effect, String(change.key), change.properties, change.onlySecrets],
    ["create", "ltm/pool /Shop/A1/web", [], false]);
  assert.equal(preview.irreversible.length, 0);
}

const refusal = operation => error => error instanceof UnsupportedError
  && error.code === "bigip.qualify.capability" && error.message.includes(operation);

test("a comparison shows the objects of a tenant and of an application", { skip }, async () => {
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(exchange)) });
  const { workloads } = adaptor.device("east-a");
  // The text, its value and the result of parse are the same declaration.
  for (const given of [declaration, JSON.parse(declaration), parse(declaration)]) {
    const draft = workloads.as3(given, { ...options, tenant: "Shop" });
    assert.ok(draft instanceof Draft);
    assert.deepEqual(draft.tenantReviews, []);
    await draft.compare();
    showsTheObjects(draft, draft.preview());
    await assert.rejects(draft.qualify(), refusal("deploy@3.56.0-10"));
  }

  for (const given of [request, JSON.parse(request)]) {
    const application = await workloads.renderFast(given);
    assert.ok(application instanceof FastApplication && Object.isFrozen(application));
    assert.deepEqual([application.template, application.tenant, application.name], ["own/pool", "Shop", "A1"]);
    assert.equal(JSON.parse(application.declaration).class, "ADC");
    const draft = workloads.fast(application, options);
    assert.equal(draft.requestId, "change-1");
    await draft.compare();
    showsTheObjects(draft, draft.preview());
    await assert.rejects(draft.qualify(), refusal("deploy-application@3.56.0-10"));
  }
  await adaptor.close();
});

test("the sync entry has the same calls", { skip }, () => {
  const adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.exchange(exchange)) });
  const { workloads } = adaptor.device("east-a");
  const application = workloads.renderFast(request, { timeout: 10_000 });
  for (const draft of [
    workloads.as3(declaration, { ...options, tenant: "Shop" }), workloads.fast(application, options),
  ]) {
    draft.compare({ timeout: 10_000 });
    showsTheObjects(draft, draft.preview());
    assert.throws(() => draft.qualify(), refusal("deploy"));
  }
  adaptor.close();
});

test("a wrong input is refused, and its text stays out of the error", { skip }, async () => {
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(exchange)) });
  const { workloads } = adaptor.device("east-a");
  assert.throws(() => workloads.as3('{"a": hidden}', { ...options, tenant: "Shop" }),
    error => error instanceof InvalidError && error.code === "bigip.c.argument" && !String(error).includes("hidden"));
  assert.throws(() => workloads.as3(declaration, options), { code: "bigip.call.option" });
  assert.throws(() => workloads.retireAs3("Common", options), { code: "bigip.preview.path" });
  assert.throws(() => workloads.retireFast({ ...options, tenant: "Shop", application: "a/b" }),
    { code: "bigip.preview.path" });
  assert.throws(() => workloads.fast({ tenant: "Shop" }, options), InvalidError);
  await assert.rejects(workloads.renderFast({ name: "own" }), { code: "bigip.fast.invalid" });
  assert.equal(workloads.retireAs3("Shop", options).requestId, "change-1");
  assert.equal(workloads.retireFast({ ...options, tenant: "Shop", application: "A1" }).requestId, "change-1");
  await adaptor.close();
});
