// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The release of an application: blue/green, or canary.

import { offline } from "../adaptor/call.mjs";
import type { ObjectId } from "../adaptor/object.mjs";
import { EstateObjectId, estateStep, manifestInput } from "../estate/estate.mjs";
import type { DesiredManifest, EstatePlanStep, Manifest } from "../estate/estate.mjs";
import type { ApplicationPlan, WeightedTarget } from "../protocol/index.mjs";

/** Listener with its blue and green targets. */
export interface Ingress {
  listener: ObjectId;
  blue: ObjectId;
  green: ObjectId;
}

/** Blue/green promotion in one stage, or canary stages. A stage maps each ingress to its green weight in basis points. */
export type Rollout = { strategy: "blue_green" } | { strategy: "canary"; stages: Array<Record<string, number>> };

/** Application topology, its two revisions and the rollout between them. */
export interface Release {
  topology: Manifest;
  blue_revision: string;
  green_revision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
}

/** Blue/green or canary release of a typed topology. */
export interface NativeRelease {
  topology: DesiredManifest;
  blueRevision: string;
  greenRevision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
}

/** Target and its part of the traffic. 10,000 basis points equals 100 percent. */
export interface TrafficWeight {
  target: EstateObjectId;
  basisPoints: number;
}

/** One rollout stage. `allocations` uses the site name as its key. */
export interface ReleaseStage {
  number: number;
  promotion: boolean;
  estateRevision: string;
  steps: EstatePlanStep[];
  allocations: Map<string, { ingress: EstateObjectId; before: TrafficWeight[]; after: TrafficWeight[] }>;
}

/** Ordered stages of a rollout. */
export interface ReleasePlan {
  application: string;
  blueRevision: string;
  greenRevision: string;
  stages: ReleaseStage[];
}

const weights = (entries: readonly WeightedTarget[]): TrafficWeight[] =>
  entries.map(({ target, basis_points }) => ({ target: new EstateObjectId(target), basisPoints: basis_points }));

/**
 * Plan the traffic stages of a release, or of a saved release document. No I/O.
 * @throws `BigipError` if the release is not valid.
 */
export function planRelease(release: NativeRelease | Release): ReleasePlan {
  const [blue, green] = "blueRevision" in release
    ? [release.blueRevision, release.greenRevision] : [release.blue_revision, release.green_revision];
  const result = offline<ApplicationPlan>("application_plan", {
    topology: manifestInput(release.topology), blue_revision: blue, green_revision: green, ingress: release.ingress,
    rollout: release.rollout,
  });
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
