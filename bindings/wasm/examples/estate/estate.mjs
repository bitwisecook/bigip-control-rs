// SPDX-License-Identifier: MIT

// Rehearse a deployment to more than one device in a web page.
// The devices are a fixture in memory, so there is no connection to a BIG-IP.

import init, { invoke } from "bigip-control-wasm";
import { EstateFixture, planRelease, useModule } from "bigip-control-wasm/browser";

/** Starts the WebAssembly module, and gives it to the classes. */
async function start() {
  await init();
  useModule(invoke);
}

/** Plans the stages of a canary release from its document. */
export async function planCanary(document) {
  await start();
  return planRelease(document);
}

/** Previews a deployment, does it, or makes it fail at the last write to show the rollback. */
export async function runEstate(fixture, mode = "preview") {
  if (!["preview", "deploy", "rollback"].includes(mode)) throw new TypeError("Invalid estate fixture mode");
  await start();

  // Make the devices in memory. For a rollback, let the publication of the service fail.
  const estate = new EstateFixture(fixture.manifest, {
    observed: fixture.observed,
    reject: mode === "rollback" ? fixture.manifest.publication : undefined,
  });

  // Preview each step, and make sure that each device is ready.
  const steps = estate.preview();
  const check = estate.check();
  if (mode === "preview" || !check.ready) return { steps, check };

  // Do the deployment. After a failure, the library restores the objects in the opposite order.
  const outcome = mode === "deploy" ? estate.deploy() : estate.rehearse();
  return { steps, check, outcome };
}
