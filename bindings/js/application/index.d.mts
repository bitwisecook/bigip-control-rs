// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { ObjectId } from "../adaptor/index.mjs";
import type { DesiredManifest, EstateObjectId, EstatePlanStep, Manifest, PlanStep } from "../estate/index.mjs";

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

/** Target and its part of the traffic in basis points. */
export interface WeightedTarget {
  target: ObjectId;
  /** 10,000 basis points equals 100 percent. */
  basis_points: number;
}

/** Ordered stages of a canary or blue/green release. */
export interface ApplicationPlan {
  application: string;
  blue_revision: string;
  green_revision: string;
  stages: Array<{
    stage: number;
    promotion: boolean;
    estate_revision: string;
    allocations: Record<string, { ingress: ObjectId; before: WeightedTarget[]; after: WeightedTarget[] }>;
    steps: PlanStep[];
  }>;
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

/** Plan the traffic stages of a release, or of a saved release document. No I/O. */
export function planRelease(release: NativeRelease | Release): ReleasePlan;
