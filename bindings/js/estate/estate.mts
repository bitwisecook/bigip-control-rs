// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The estate: the manifest of an application over more than one authority.

import { offline, wait } from "../adaptor/call.mjs";
import { SETTINGS, overDrivers, reply } from "../adaptor/drivers.mjs";
import type { DriverSettings } from "../adaptor/drivers.mjs";
import { isBigipError } from "../adaptor/errors.mjs";
import type { ObjectId, Observation } from "../adaptor/object.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import { optionsOf } from "../internal.mjs";
import { ObjectPath } from "../model/_values.mjs";
import type { Endpoint, JsonValue } from "../model/index.mjs";
import { SecretToken } from "../secret/secret.mjs";
import type { SecretMap } from "../secret/secret.mjs";
import type { Driver } from "../transport/index.mjs";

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

/** Observations and faults of an isolated fixture. */
export interface EstateFixtureOptions {
  observed?: Array<{ id: ObjectId; observation: Observation }> | undefined;
  reject?: ObjectId | undefined;
  failVerification?: ObjectId | undefined;
  rollbackAfterApply?: boolean | undefined;
  blockDrain?: boolean | undefined;
  /**
   * Secret map of the agent for each authority. The checks then refuse a secret that its agent does not supply.
   * Without this, they accept each secret.
   */
  agents?: Record<string, SecretMap> | undefined;
}

/** Key of a planned object. `path` and `partition` are null when the authority gives an unqualified name. */
export class EstateObjectId implements ObjectId {
  readonly #path: ObjectPath | null;
  readonly authority: string;
  readonly kind: string;
  readonly name: string;

  constructor({ authority, kind, name }: ObjectId) {
    this.authority = authority;
    this.kind = kind;
    this.name = name;
    this.#path = pathOf(name);
    Object.freeze(this);
  }

  /** Partition: the first folder of the name, or null when the authority gives an unqualified name. */
  get partition(): string | null { return this.#path?.partition ?? null; }
  /** Qualified path, or null when the authority gives an unqualified name. */
  get path(): ObjectPath | null { return this.#path; }
}

function pathOf(name: string): ObjectPath | null {
  if (!name.startsWith("/")) return null;
  try {
    return new ObjectPath(name);
  } catch (error) {
    if (isBigipError(error)) return null;
    throw error;
  }
}

/** One planned change and the objects that must be ready first. `activation` is true if the step activates traffic. */
export interface EstatePlanStep {
  id: EstateObjectId;
  requires: EstateObjectId[];
  activation: boolean;
}

/** Plan step after comparison with the observations. `reason` explains a blocked action. */
export interface EstatePreviewStep extends EstatePlanStep {
  action: "create" | "update" | "already_satisfied" | "blocked";
  reason: string | null;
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

/** Result of a check. `ready` is true if nothing prevents the deployment. */
export interface DeploymentCheck {
  ready: boolean;
  blockers: Array<{ id: EstateObjectId | null; reason: string }>;
}

interface RawStep { readonly id: ObjectId; readonly requires: readonly ObjectId[]; readonly activation: boolean }
type RawPreviewStep = RawStep & Pick<EstatePreviewStep, "action" | "reason">;

export function estateStep<S extends RawStep>({ id, requires, ...step }: S) {
  return { ...step, id: new EstateObjectId(id), requires: requires.map(value => new EstateObjectId(value)) };
}

interface RawOutcome extends Omit<DeploymentOutcome, "pending" | "writes" | "observed"> {
  readonly pending: readonly ObjectId[];
  readonly writes: readonly { object: ObjectId; restoring: boolean; applied: boolean }[];
  readonly observed: readonly { id: ObjectId; observation: Observation }[];
}

function deploymentOutcome(result: RawOutcome): DeploymentOutcome {
  return {
    ...result,
    pending: result.pending.map(id => new EstateObjectId(id)),
    writes: result.writes.map(({ object, ...write }) => ({ ...write, object: new EstateObjectId(object) })),
    observed: result.observed.map(({ id, observation }) => ({ id: new EstateObjectId(id), observation })),
  };
}

function deploymentCheck(
  { ready, blockers }: { ready: boolean; blockers: readonly { id: ObjectId | null; reason: string }[] },
): DeploymentCheck {
  return {
    ready, blockers: blockers.map(({ id, reason }) => ({ id: id === null ? null : new EstateObjectId(id), reason })),
  };
}

/**
 * Find the secrets that the agent of each authority must supply. No I/O. Before a deployment, use `SecretAgent.check`
 * for each of them.
 */
export function estateSecrets(manifest: DesiredManifest | Manifest): Map<string, SecretToken[]> {
  const found = offline<Record<string, readonly { secret: string; source?: string; version?: string }[]>>(
    "estate_secrets", { manifest: manifestInput(manifest) });
  return new Map(Object.entries(found).map(([authority, tokens]) =>
    [authority, tokens.map(({ secret, ...options }) => new SecretToken(secret, options))]));
}

/** Manifest with one connected driver for each authority. It only reads. */
export class Estate {
  readonly #manifest: DesiredManifest | Manifest;
  readonly #drivers: Readonly<Record<string, Driver>> | ReadonlyMap<string, Driver>;
  readonly #settings: DriverSettings;

  /** The options have the credentials function, and the resolver, also for the passphrase of an archive. */
  constructor(
    manifest: DesiredManifest | Manifest, drivers: Readonly<Record<string, Driver>> | ReadonlyMap<string, Driver>,
    options?: DriverSettings,
  ) {
    const { secrets, credentials } = optionsOf(options, SETTINGS);
    this.#manifest = manifest;
    this.#drivers = drivers;
    this.#settings = { secrets, credentials };
    Object.freeze(this);
  }

  /** Compare the manifest with the devices. `diagnostics` contains the reads that failed. */
  async preview(options?: WaitOptions): Promise<{ steps: EstatePreviewStep[]; diagnostics: ReadDiagnostic[] }> {
    const start = overDrivers(this.#drivers, "estate_preview_drivers", { manifest: manifestInput(this.#manifest) },
      this.#settings);
    return wait(options, start, reply((found: {
      steps: readonly RawPreviewStep[];
      diagnostics: readonly { id: ObjectId; code: string; message: string; class: string; delivery: string }[];
    }) => ({
      steps: found.steps.map(estateStep),
      diagnostics: found.diagnostics.map(({ id, code, message, class: classification, delivery }) => ({
        id: new EstateObjectId(id), code, message, classification, delivery,
      })),
    })));
  }
}

/** Manifest with observations that you supply. It applies and compensates in memory, and opens no connection. */
export class EstateFixture {
  readonly #input: Readonly<Record<string, unknown>>;

  constructor(manifest: DesiredManifest | Manifest, options?: EstateFixtureOptions) {
    const { observed, reject, failVerification, rollbackAfterApply, blockDrain, agents } = optionsOf(options,
      ["observed", "reject", "failVerification", "rollbackAfterApply", "blockDrain", "agents"]);
    this.#input = {
      manifest: manifestInput(manifest), observed, reject, fail_verification: failVerification,
      rollback_after_apply: rollbackAfterApply, block_drain: blockDrain, agents,
    };
    Object.freeze(this);
  }

  /** Compare the manifest with the observations, in dependency order. */
  preview(): EstatePreviewStep[] {
    const { manifest, observed } = this.#input;
    return offline<readonly RawPreviewStep[]>("estate_preview", { manifest, observed }).map(estateStep);
  }

  /** Report if the deployment can start, and the reason for each blocker. */
  check(): DeploymentCheck { return deploymentCheck(offline("estate_check_fixture", this.#input)); }

  /** Apply the changes, and compensate after a failure. */
  deploy(): DeploymentOutcome { return deploymentOutcome(offline("estate_deploy_fixture", this.#input)); }

  /** Apply and compensate. */
  rehearse(): DeploymentOutcome { return deploymentOutcome(offline("estate_rehearse", this.#input)); }
}

/** A manifest as the library reads it. */
export function manifestInput(manifest: DesiredManifest | Manifest): object {
  return {
    ...manifest,
    sites: manifest.sites.map(site => ({
      name: site.name, listener: site.listener, dns_member: "dnsMember" in site ? site.dnsMember : site.dns_member,
    })),
  };
}
