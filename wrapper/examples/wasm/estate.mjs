// SPDX-License-Identifier: MIT

import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

async function connect() {
  await init();
  return createBrowserClient(invoke);
}

export async function planRelease(document) {
  const client = await connect();
  return client.planRelease(document);
}

export async function runEstate(fixture, mode = "preview") {
  if (!["preview", "deploy", "rollback"].includes(mode)) throw new TypeError("Invalid estate fixture mode");
  const client = await connect();
  const estate = client.estate(fixture.manifest, {
    observed: fixture.observed,
    reject: mode === "rollback" ? fixture.manifest.publication : undefined,
  });
  const preview = estate.preview();
  const check = estate.check();
  if (mode === "preview" || !check.ready) return { preview, check };
  const outcome = mode === "deploy" ? estate.deploy() : estate.rehearse();
  return { preview, check, outcome };
}
