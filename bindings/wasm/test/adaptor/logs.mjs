// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { checkLogEvidence } from "../../../js/test/adaptor/logs.fixture.mjs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const wasm = await import(moduleUrl);
const { openLogReader } = await import(browserUrl);
wasm.initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

let requests = 0;
globalThis.fetch = () => {
  ++requests;
  throw new Error("offline log evidence attempted a request");
};
checkLogEvidence(origin => openLogReader(origin, wasm));
assert.equal(requests, 0);
