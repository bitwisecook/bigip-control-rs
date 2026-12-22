// SPDX-License-Identifier: MIT

// The plan of a release. The package exports it through application/index.mjs.

import { offline } from "../adaptor/call.mjs";
import { EstateObjectId, estateStep, manifestInput } from "../estate/estate.mjs";

/**
 * Plans the traffic stages of a blue/green or canary release. No I/O.
 * @param {object} release Release with camelCase fields, or a saved release document.
 * @returns {object} The ordered stages of the rollout.
 * @throws {BindingError} If the release is not valid.
 */
export function planRelease(release) {
  const result = offline("application_plan", {
    topology: manifestInput(release.topology), blue_revision: release.blueRevision ?? release.blue_revision,
    green_revision: release.greenRevision ?? release.green_revision, ingress: release.ingress, rollout: release.rollout,
  });
  const weights = entries => entries.map(({ target, basis_points }) => ({ target: new EstateObjectId(target), basisPoints: basis_points }));
  return {
    application: result.application, blueRevision: result.blue_revision, greenRevision: result.green_revision,
    stages: result.stages.map(stage => ({
      number: stage.stage, promotion: stage.promotion, estateRevision: stage.estate_revision,
      steps: stage.steps.map(estateStep),
      allocations: new Map(Object.entries(stage.allocations).map(([site, allocation]) => [
        site, { ingress: new EstateObjectId(allocation.ingress), before: weights(allocation.before), after: weights(allocation.after) },
      ])),
    })),
  };
}
