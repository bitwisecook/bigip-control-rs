// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const [entry, browser, assertions, archive, scf] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers, NativeProjectedSnapshot } = await import(entry);
const { certificateFindings, sslProfileFindings } = await import(browser);
const { profileKeys, verifyTlsFindings } = await import(pathToFileURL(assertions));
initSync({ module: readFileSync(new URL("index_bg.wasm", entry)) });

function project(device, kind, names, inspect) {
  const keys = names.map(([kind, name]) => device.key(kind, name));
  const view = device.loadView(kind, keys, "[]", false, false);
  try {
    return inspect(view);
  } finally {
    view.free();
  }
}

const drivers = new NativeDrivers();
drivers.addArchive("archive", "fixture.ucs", readFileSync(archive), "ucs");
drivers.addArchive("scf", "fixture.scf", readFileSync(scf), "scf");
const adaptor = NativeAdaptor.open(drivers);
drivers.free();
const ucs = adaptor.device("archive");
const saved = adaptor.device("scf");
let report, files, profiles;
try {
  report = project(ucs, "sys/file/ssl-cert", [], certificateFindings);
  files = project(saved, "sys/file/ssl-cert", [], certificateFindings);
  profiles = project(saved, null, profileKeys, sslProfileFindings);
} finally {
  saved.free();
  ucs.free();
  adaptor.free();
}
verifyTlsFindings(report, files, profiles);
const value = (type, value) => ({ state: "known", value: { type, value } });
const observed = NativeProjectedSnapshot.fromDocuments([JSON.stringify({
  authority: "edge", member: "machineId:lab", version: "21.1.0.4", build: "0.0.3", read_at_ms: 123,
  observations: [{
    key: { kind: "sys/file/ssl-cert", name: "/Common/pinned.crt" },
    source: "rest", presence: "present", revision: "21", parts: [],
    fields: {
      "expiration-date": value("integer", "9007199254740993"),
      "certificate-key-size": value("integer", "2048"),
      "key-type": value("text", "rsa"),
    },
  }, {
    key: { kind: "ltm/profile/client-ssl", name: "/Common/clientssl" },
    source: "rest", presence: "present", revision: "21", parts: [],
    fields: { "cipher-group": value("text", "none"), ciphers: value("text", "ECDHE:!RC4") },
  }],
})]);
let pinned, settings;
try {
  pinned = certificateFindings(observed);
  settings = sslProfileFindings(observed);
} finally {
  observed.free();
}
assert.deepEqual(pinned.unread, []);
assert.equal(pinned.certificates[0].expiresUnixNs, 9_007_199_254_740_993_000_000_000n);
assert.deepEqual(pinned.certificates[0].key, { algorithm: "rsa", bits: 2048, curve: null });
assert.equal(settings.length, 1);
assert.deepEqual(settings[0].ciphers, { kind: "suites", value: "ECDHE:!RC4" });
console.log("Wasm: archive and projected inventory TLS findings verified");
