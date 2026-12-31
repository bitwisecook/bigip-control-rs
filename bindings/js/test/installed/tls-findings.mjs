// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

const [assertions, archive, scf] = process.argv.slice(2);
const { profileKeys, verifyTlsFindings } = await import(pathToFileURL(assertions));

for (const [mode, api] of [["async", asyncApi], ["sync", syncApi]]) {
  const adaptor = await api.Adaptor.open({
    archive: new api.ArchiveDriver(api.Connection.file(archive)),
    scf: new api.ArchiveDriver(api.Connection.file(scf)),
  });
  let report, files, profiles;
  try {
    report = api.certificateFindings(await adaptor.device("archive").load({ kind: "sys/file/ssl-cert" }));
    const saved = adaptor.device("scf");
    files = api.certificateFindings(await saved.load({ kind: "sys/file/ssl-cert" }));
    const keys = profileKeys.map(([kind, name]) => saved.key(kind, name));
    profiles = api.sslProfileFindings(await saved.load({ keys }));
  } finally {
    await adaptor.close();
  }
  verifyTlsFindings(report, files, profiles);
  assert.throws(() => api.certificateFindings({}), TypeError);
  assert.throws(() => api.sslProfileFindings({}), TypeError);
  console.log(`Node ${mode}: TLS findings verified`);
}
