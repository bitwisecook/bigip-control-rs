// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A view: the differences of the drivers of a device, by field and by object.

import test from "node:test";
import assert from "node:assert/strict";
import { View } from "../../dist/adaptor/view.mjs";
import { POOL, WEB1 } from "./lab.mjs";

test("a view joins the differences of each field and gives them to its object", () => {
  const text = value => ({ name: "description", state: "known", value: { type: "text", value } });
  const ratio = value => ({ name: "ratio", state: "known", value: { type: "integer", value } });
  const member = { kind: "ltm/pool/members", name: WEB1, parent: { kind: "ltm/pool", name: POOL } };
  const part = { key: member, source: "tmsh", presence: "present", revision: null,
    fields: [ratio(2n)], sources: [], parts: [] };
  const raw = {
    authority: "east-a",
    observations: [{ key: { kind: "ltm/pool", name: POOL }, source: "tmsh", presence: "present", revision: null,
      fields: [text("a"), { name: "monitor", state: "unset" }], sources: [["monitor", "rest"]],
      parts: [[WEB1, part]] }],
    differences: [
      { key: { kind: "ltm/pool", name: POOL }, field: "description", keptSource: "tmsh", kept: text("a"), source: "rest",
        other: text("b") },
      { key: { kind: "ltm/pool", name: POOL }, field: "description", keptSource: "tmsh", kept: text("a"), source: "archive",
        other: text("c") },
      { key: member, field: "ratio", keptSource: "tmsh", kept: ratio(2n), source: "rest",
        other: ratio(3n) },
    ],
  };
  const view = new View(raw);
  const [pool, web1] = view.differences();
  assert.equal(view.differences().length, 2);
  assert.equal(pool.key.toString(), `ltm/pool ${POOL}`);
  assert.equal(pool.field, "description");
  assert.equal(pool.source, "tmsh");
  assert.deepEqual(pool.kept, text("a"));
  assert.deepEqual(pool.others, [{ source: "rest", field: text("b") }, { source: "archive", field: text("c") }]);
  assert.ok(Object.isFrozen(pool) && Object.isFrozen(pool.others));
  assert.deepEqual(web1.others, [{ source: "rest", field: ratio(3n) }]);
  const observed = view.values()[0];
  assert.equal(observed.sourceOf("monitor"), "rest");
  assert.equal(observed.sourceOf("description"), "tmsh");
  assert.deepEqual([...observed.sources], [["monitor", "rest"]]);
  assert.deepEqual([...observed.differences.keys()], ["description"]);
  assert.equal(observed.differences.get("description"), pool.others);
  assert.deepEqual(observed.parts.get(WEB1).differences.get("ratio"), web1.others);
  assert.throws(() => observed.differences.set("x", []), TypeError);
});
