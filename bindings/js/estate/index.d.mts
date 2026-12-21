// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { Endpoint, JsonValue, ObjectPath } from "../model/index.mjs";
import type { Driver } from "../transport/index.mjs";
import type { SecretMap, SecretToken } from "../secret/index.mjs";
import type { ObjectId, Observation } from "../adaptor/index.mjs";

/** Authority with its kind, its writer and the members that the writer controls. */
export interface Authority {
  kind: "ltm" | "dns" | "waf" | "firewall";
  writer: string;
  members: string[];
}

/** Desired object and the objects that it depends on. A borrowed object belongs to another owner. */
export interface EstateObject {
  id: ObjectId;
  desired: JsonValue;
  requires?: ObjectId[];
  borrowed?: boolean;
}

/** Listener of one site and the DNS member that publishes it. */
export interface ServingPath {
  name: string;
  listener: ObjectId;
  dns_member: ObjectId;
}

/** Application topology and the desired objects of the estate. */
export interface Manifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: ServingPath[];
  publication: ObjectId;
  objects: EstateObject[];
}

/** Manifest and optional observations. A missing observation blocks the change of that object. */
export interface EstateInput {
  manifest: Manifest;
  observed?: Array<{ id: ObjectId; observation: Observation }>;
}

/** One planned change and the objects that must be ready first. */
export interface PlanStep {
  id: ObjectId;
  requires: ObjectId[];
  activation: boolean;
}

/** Plan step after comparison with the observations. `reason` explains a blocked action. */
export type PreviewStep = PlanStep & {
  action: "create" | "update" | "already_satisfied" | "blocked";
  reason: string | null;
};

/** Desired topology. Its endpoint fields can contain `Endpoint` objects. */
export interface DesiredManifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: Array<{ name: string; listener: ObjectId; dnsMember: ObjectId }>;
  publication: ObjectId;
  objects: Array<{
    id: ObjectId;
    desired: Record<string, JsonValue | Endpoint | SecretToken | Array<Endpoint | {name: string; address: Endpoint}>>;
    requires?: ObjectId[]; borrowed?: boolean;
  }>;
}

/** One connected driver for each authority, or an isolated fixture with optional faults. */
export type EstateTarget = { drivers: Record<string, Driver> } | {
  observed?: Array<{ id: ObjectId; observation: Observation }>;
  reject?: ObjectId;
  failVerification?: ObjectId;
  rollbackAfterApply?: boolean;
  blockDrain?: boolean;
  /**
   * Secret map of the agent for each authority. The checks then refuse a secret that its agent does not supply.
   * Without this, they accept each secret.
   */
  agents?: Record<string, SecretMap>;
};

/** Key of a planned object. `path` and `partition` are null when the authority gives an unqualified name. */
export class EstateObjectId implements ObjectId {
  constructor(id: ObjectId);
  readonly authority: string;
  readonly kind: string;
  readonly name: string;
  readonly partition: string | null;
  readonly path: ObjectPath | null;
}

/** One planned change and the objects that must be ready first. `activation` is true if the step activates traffic. */
export interface EstatePlanStep extends PlanStep {
  id: EstateObjectId;
  requires: EstateObjectId[];
}

/** Plan step after comparison with the observations. `reason` explains a blocked action. */
export interface EstatePreviewStep extends EstatePlanStep {
  action: PreviewStep["action"];
  reason: PreviewStep["reason"];
}

/** Failed read of one object in a connected preview. */
export interface ReadDiagnostic {
  id: EstateObjectId;
  code: string;
  message: string;
  classification: string;
  delivery: string;
}

/** Result of a fixture deployment. `pending` lists the objects that still have a compensation to do. */
export interface DeploymentOutcome {
  mode: "apply" | "rollback" | "complete" | "rolled_back";
  failure: string | null;
  pending: EstateObjectId[];
  writes: Array<{ object: EstateObjectId; restoring: boolean; applied: boolean }>;
  observed: Array<{ id: EstateObjectId; observation: Observation }>;
}

/** Manifest bound to connected drivers or to an isolated fixture. An estate does not write to a device. */
export class Estate {
  /**
   * Find the secrets that the agent of each authority must supply. This opens no connection. Before a deployment,
   * use `SecretAgent.check` for each of them.
   */
  secrets(): Map<string, SecretToken[]>;
  preview(): { steps: EstatePreviewStep[]; diagnostics: ReadDiagnostic[] };
  check(): { ready: boolean; blockers: Array<{ id: EstateObjectId | null; reason: string }> };
  deploy(): DeploymentOutcome;
  rehearse(): DeploymentOutcome;
}
