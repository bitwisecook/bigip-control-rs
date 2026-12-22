// SPDX-License-Identifier: MIT

// The estate. The package exports it through estate/index.mjs.

import { offline } from "../adaptor/call.mjs";
import { overDrivers } from "../adaptor/drivers.mjs";
import { ObjectPath } from "../model/_values.mjs";
import { SecretToken } from "../secret/secret.mjs";

/** Key of a planned object in one authority. */
export class EstateObjectId {
  #path;

  constructor({ authority, kind, name }) {
    this.authority = authority;
    this.kind = kind;
    this.name = name;
    this.#path = null;
    if (name.startsWith("/")) {
      try {
        this.#path = new ObjectPath(name);
      } catch (error) {
        if (!(error instanceof TypeError)) throw error;
      }
    }
    Object.freeze(this);
  }

  /**
   * Partition: the first folder of the name, or null when the authority gives an unqualified name.
   * @type {string|null}
   */
  get partition() { return this.#path?.partition ?? null; }

  /**
   * Qualified path, or null when the authority gives an unqualified name.
   * @type {ObjectPath|null}
   */
  get path() { return this.#path; }
}

export function estateStep({ id, requires, ...step }) {
  return { ...step, id: new EstateObjectId(id), requires: requires.map(value => new EstateObjectId(value)) };
}

function deploymentOutcome(result) {
  return {
    ...result,
    pending: result.pending.map(id => new EstateObjectId(id)),
    writes: result.writes.map(({ object, ...write }) => ({ ...write, object: new EstateObjectId(object) })),
    observed: result.observed.map(({ id, observation }) => ({ id: new EstateObjectId(id), observation })),
  };
}

function deploymentCheck({ ready, blockers }) {
  return {
    ready, blockers: blockers.map(({ id, reason }) => ({ id: id === null ? null : new EstateObjectId(id), reason })),
  };
}

/**
 * Finds the secrets that the agent of each authority must supply. No I/O. Before a deployment, use `SecretAgent.check`
 * for each of them.
 * @param {object} manifest Manifest of the estate.
 * @returns {Map<string, SecretToken[]>} Secrets, by the name of the authority.
 * @throws {BindingError} If the manifest is not valid.
 */
export function estateSecrets(manifest) {
  const found = offline("estate_secrets", { manifest: manifestInput(manifest) });
  return new Map(Object.entries(found).map(([authority, tokens]) =>
    [authority, tokens.map(({ secret, ...options }) => new SecretToken(secret, options))]));
}

/**
 * Manifest with one connected driver for each authority: a `RestDriver`, a `TmshDriver` or an `ArchiveDriver`. It only
 * reads. Each call gives a Promise, and takes `{ signal }`.
 */
export class Estate {
  #manifest;
  #drivers;
  #providers;

  /**
   * @param {object} manifest Manifest of the estate.
   * @param {Record<string, Driver>|Map<string, Driver>} drivers Driver of each authority.
   * @param {object} [options] Settings.
   * @param {Providers} [options.providers] The credentials function, and the resolver for the passphrase of an archive.
   */
  constructor(manifest, drivers, { providers = null } = {}) {
    this.#manifest = manifest;
    this.#drivers = drivers;
    this.#providers = providers;
    Object.freeze(this);
  }

  /**
   * Compare the manifest with the devices. `diagnostics` contains the reads that failed.
   * @param {object} [options] Settings.
   * @param {AbortSignal} [options.signal] Stops the wait.
   */
  async preview(options) {
    const { steps, diagnostics } = await this.#read("estate_preview_drivers", options);
    return {
      steps: steps.map(estateStep),
      diagnostics: diagnostics.map(({ id, code, message, class: classification, delivery }) => ({
        id: new EstateObjectId(id), code, message, classification, delivery,
      })),
    };
  }

  /**
   * Report the reasons that prevent a deployment. Because an estate does not write to a device, there is always one.
   * @param {object} [options] Settings.
   * @param {AbortSignal} [options.signal] Stops the wait.
   */
  async check(options) { return deploymentCheck(await this.#read("estate_check_deployment", options)); }

  #read(operation, { signal } = {}) {
    return overDrivers(this.#drivers, operation, { manifest: manifestInput(this.#manifest), drivers: {} },
      { signal, providers: this.#providers });
  }
}

/** Manifest with observations that you supply. It applies and compensates in memory, and opens no connection. */
export class EstateFixture {
  #input;

  /**
   * @param {object} manifest Manifest of the estate.
   * @param {object} [options] Observations and faults.
   * @param {object[]} [options.observed] Observations. A missing observation blocks the change of that object.
   * @param {object} [options.reject] Object whose write the fixture refuses.
   * @param {object} [options.failVerification] Object whose read after the write differs.
   * @param {boolean} [options.rollbackAfterApply] Compensate after a complete deployment.
   * @param {boolean} [options.blockDrain] Refuse to drain the connections.
   * @param {Record<string, SecretMap>} [options.agents] Secret map of the agent for each authority. The checks then
   * refuse a secret that its agent does not supply. Without this, they accept each secret.
   */
  constructor(manifest, { observed, reject, failVerification, rollbackAfterApply, blockDrain, agents } = {}) {
    this.#input = {
      manifest: manifestInput(manifest), observed, reject, fail_verification: failVerification,
      rollback_after_apply: rollbackAfterApply, block_drain: blockDrain, agents,
    };
    Object.freeze(this);
  }

  /** Compare the manifest with the observations, in dependency order. */
  preview() {
    const { manifest, observed } = this.#input;
    return offline("estate_preview", { manifest, observed }).map(estateStep);
  }

  /** Report if the deployment can start, and the reason for each blocker. */
  check() { return deploymentCheck(offline("estate_check_fixture", this.#input)); }

  /** Apply the changes, and compensate after a failure. */
  deploy() { return deploymentOutcome(offline("estate_deploy_fixture", this.#input)); }

  /** Apply and compensate. */
  rehearse() { return deploymentOutcome(offline("estate_rehearse", this.#input)); }
}

export function manifestInput(manifest) {
  return {
    ...manifest,
    sites: manifest.sites.map(({ name, listener, dnsMember, dns_member }) => ({
      name, listener, dns_member: dnsMember ?? dns_member,
    })),
  };
}
