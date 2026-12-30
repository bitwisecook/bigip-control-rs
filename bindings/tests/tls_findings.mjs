// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";

export const profileKeys = [
  ["ltm/profile/client-ssl", "/Shop/legacy"],
  ["ltm/profile/client-ssl", "/Shop/pqc"],
  ["ltm/profile/client-ssl", "/Shop/pqc-without-tls13"],
  ["ltm/profile/client-ssl", "/Shop/unknown"],
  ["ltm/profile/server-ssl", "/Shop/to-origin"],
  ["ltm/cipher/group", "/Common/pqc"],
  ["ltm/cipher/rule", "/Common/pqc"],
];

export function verifyTlsFindings(report, files, profiles) {
  assert.equal(report.certificates.length, 4);
  assert.deepEqual(report.unread, []);
  const [, leaf, issuer] = report.certificates;
  assert.equal(leaf.path, "/Common/www.crt");
  assert.equal(leaf.position, 1);
  assert.equal(leaf.expiresUnixNs, 1_804_895_999_000_000_000n);
  assert.equal(leaf.subject, "CN=www.example.test,O=Example,C=AU");
  assert.match(leaf.issuer, /Example Issuing CA/);
  assert.deepEqual(leaf.key, { algorithm: "ec", bits: 256, curve: "prime256v1" });
  assert.equal(issuer.path, leaf.path);
  assert.equal(issuer.position, 2);
  assert.deepEqual(issuer.key, { algorithm: "rsa", bits: 3072, curve: null });
  assert.ok([report, report.certificates, leaf, leaf.key].every(Object.isFrozen));

  assert.deepEqual(files.certificates, []);
  assert.equal(files.unread.length, 3);
  assert.equal(files.unread[1].path, "/Common/www.crt");
  assert.ok(files.unread[1].reason);
  assert.ok(Object.isFrozen(files.unread[1]));

  assert.deepEqual(profiles, [
    { path: "/Shop/legacy", side: "clientside", ciphers: { kind: "suites", value: "ECDHE:!RC4" }, postQuantumGroups: [] },
    { path: "/Shop/pqc", side: "clientside", ciphers: { kind: "group", value: "/Common/pqc" }, postQuantumGroups: ["X25519MLKEM768"] },
    { path: "/Shop/pqc-without-tls13", side: "clientside", ciphers: { kind: "group", value: "/Common/pqc" }, postQuantumGroups: [] },
    { path: "/Shop/unknown", side: "clientside", ciphers: null, postQuantumGroups: null },
    { path: "/Shop/to-origin", side: "serverside", ciphers: { kind: "group", value: "/Common/f5-default" }, postQuantumGroups: [] },
  ]);
  assert.ok([profiles, profiles[1], profiles[1].ciphers, profiles[1].postQuantumGroups].every(Object.isFrozen));
}
