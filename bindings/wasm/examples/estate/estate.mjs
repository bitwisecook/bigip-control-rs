// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { EstateFixture, planRelease, useModule } from "bigip-control-wasm/browser";

async function start() {
  await init();
  useModule(invoke);
}

export async function planCanary(document) {
  await start();
  return planRelease(document);
}

export async function runEstate(fixture, mode = "preview") {
  if (!["preview", "deploy", "rollback"].includes(mode)) throw new TypeError("Invalid estate fixture mode");
  await start();
  const estate = new EstateFixture(fixture.manifest, {
    observed: fixture.observed,
    reject: mode === "rollback" ? fixture.manifest.publication : undefined,
  });
  const steps = estate.preview();
  const check = estate.check();
  if (mode === "preview" || !check.ready) return { steps, check };
  const outcome = mode === "deploy" ? estate.deploy() : estate.rehearse();
  return { steps, check, outcome };
}
