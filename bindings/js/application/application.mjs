// SPDX-License-Identifier: MIT

// The plan of a release. The package exports its types through application/index.d.mts.

import { EstateObjectId, estateStep } from "../estate/estate.mjs";

export function releasePlan(result) {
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
