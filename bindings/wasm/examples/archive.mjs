// SPDX-License-Identifier: MIT

import init, { ArchiveReader, invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

export async function readTopology(file, format, folder = "/Tenant/App") {
  await init();
  const reader = new ArchiveReader(new Uint8Array(await file.arrayBuffer()), format);
  try {
    const snapshot = createBrowserClient(invoke).archive(reader);
    const virtual = snapshot.virtualServer(`${folder}/checkout`).readConfiguration();
    const pool = virtual.pool;
    const configuration = pool?.readConfiguration();
    const wideIp = snapshot.wideIp(`${folder}/checkout.example.test`);
    return {
      destination: String(virtual.destination),
      pool: pool ? String(pool.path) : null,
      memberNames: pool ? pool.observe("members").observation.value?.members ?? null : [],
      members: configuration?.members.map(member => ({
        name: member.name, endpoint: member.endpoint?.toString() ?? null,
      })) ?? [],
      monitorPolicy: configuration?.monitorPolicy ?? null,
      monitors: pool?.monitors.map(monitor => ({
        path: String(monitor.path), type: monitor.type, ...monitor.readTiming(),
      })) ?? [],
      rules: virtual.rules.map(rule => ({ path: String(rule.path), source: rule.source })),
      dns: {
        recordType: wideIp.recordType,
        pools: wideIp.pools.map(pool => ({
          path: String(pool.path), recordType: pool.recordType, members: pool.memberNames,
        })),
      },
    };
  } finally {
    reader.free();
  }
}
