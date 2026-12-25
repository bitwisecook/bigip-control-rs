// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The value of a database variable in its own type. fixtures/variables/README.md has the table of the values.

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import { fileURLToPath } from "node:url";
import { Adaptor, ArchiveDriver, Connection, UnsupportedError, isBigipError } from "bigip-control";
import { Endpoint, OutsideRange } from "bigip-control/model";
import * as sys from "bigip-control/model/sys";

const UCS = fileURLToPath(new URL("../../../../fixtures/variables/backup.ucs", import.meta.url));

async function loaded(t, connection, format) {
  const adaptor = await Adaptor.open({ saved: new ArchiveDriver(connection, { format }) });
  t.after(() => adaptor.close());
  const view = await adaptor.device("saved").load({ kind: "sys/db" });
  return name => sys.Db.find(view, name);
}

test("a database variable has its own type, its default and its range", async t => {
  const find = await loaded(t, Connection.file(UCS), "ucs");

  const flag = find("lab.switch");
  assert.deepEqual([flag.value, flag.typedValue, flag.typedDefault], ["enable", true, false]);
  const color = find("lab.color");
  assert.deepEqual([color.typedValue, color.permits],
    ["green", { type: "words", words: ["blue", "green"], text: "one of blue, green" }]);
  assert.ok(Object.isFrozen(color.permits) && Object.isFrozen(color.permits.words));

  const count = find("lab.count");
  assert.ok(count.typedValue instanceof OutsideRange);
  assert.equal(count.typedValue.text, "17");
  assert.equal(count.typedDefault, -1);
  const { type, min, max } = count.permits;
  assert.deepEqual([type, min, max], ["integer", -1, 16]);

  const large = find("lab.large");
  assert.deepEqual([large.typedValue, large.typedDefault, large.permits.min], [7, 2n ** 64n - 1n, null]);
  const address = find("lab.address");
  assert.ok(address.typedValue instanceof Endpoint);
  assert.deepEqual([address.typedValue.ip, address.typedValue.routeDomain, address.typedValue.port], ["192.0.2.1", 2, null]);
  assert.equal(address.typedDefault, null);

  const secret = find("lab.password");
  assert.throws(() => secret.typedValue, error => isBigipError(error) && !inspect(error).includes("hunter2"));
  assert.equal(secret.permits.type, "text");
  assert.throws(() => new OutsideRange(null, "17"), TypeError);
});

test("an SCF has no range, so its variable has only text", async t => {
  const scf = Buffer.from('#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value "enable"\n}\n');
  const variable = (await loaded(t, Connection.bytes("saved.scf", scf), "scf"))("lab.switch");
  assert.equal(variable.value, "enable");
  for (const name of ["typedValue", "typedDefault", "permits"]) {
    assert.throws(() => variable[name], error => error instanceof UnsupportedError
      && error.code === "bigip.view.not-provided", name);
  }
});
