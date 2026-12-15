// SPDX-License-Identifier: MIT

import init, { ArchiveReader, invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

export async function readVirtualServer(file, format, path = "/Tenant/App/checkout") {
  await init();
  const bytes = new Uint8Array(await file.arrayBuffer());
  const reader = new ArchiveReader(bytes, format);
  try {
    const snapshot = createBrowserClient(invoke).archive(reader);
    const virtual = snapshot.virtualServer(path).readConfiguration();
    const pool = virtual.pool;
    const configuration = pool?.readConfiguration();
    return {
      destination: virtual.destination.toString(),
      pool: pool?.path.toString() ?? null,
      members: configuration?.members.map(member => ({
        name: member.name,
        endpoint: member.endpoint?.toString() ?? null,
      })) ?? [],
      revision: virtual.revision,
      poolRevision: configuration?.revision ?? null,
      monitorPolicy: configuration?.monitorPolicy ?? null,
      monitors: configuration?.monitorPolicy.monitors.map(path => ({
        path: String(path),
        timing: snapshot.monitor(path).readTiming(),
      })) ?? [],
      rules: virtual.rules.map(rule => rule.path.toString()),
    };
  } finally {
    reader.free();
  }
}
