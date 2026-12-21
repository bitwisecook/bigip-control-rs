// SPDX-License-Identifier: MIT

// The estate. The package exports it through estate/index.mjs.

import { ObjectPath } from "../model/index.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { settingsOf } from "../transport/transport.mjs";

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

/** Manifest bound to connected drivers or to an isolated fixture. */
export class Estate {
  constructor(client, manifest, target = {}) {
    this.client = client;
    this.manifest = manifest;
    this.target = target;
  }

  _input() {
    const { drivers, observed, reject, failVerification, rollbackAfterApply, blockDrain, agents } = this.target;
    if (Object.values(drivers ?? {}).some(driver => typeof driver._invoke === "function")) {
      throw new TypeError("an estate needs drivers of the library");
    }
    return drivers === undefined ? {
      manifest: manifestInput(this.manifest), observed, reject, fail_verification: failVerification,
      rollback_after_apply: rollbackAfterApply, block_drain: blockDrain, agents,
    } : {
      manifest: manifestInput(this.manifest), drivers: Object.fromEntries(
        Object.entries(drivers).map(([authority, driver]) => [authority, settingsOf(driver)]),
      ),
    };
  }

  /**
   * Find the secrets that the agent of each authority must supply. This opens no connection. Before a deployment,
   * use `SecretAgent.check` for each of them.
   * @returns {Map<string, SecretToken[]>} Secrets, by the name of the authority.
   */
  secrets() {
    const found = this.client._request("estate_secrets", { manifest: manifestInput(this.manifest) });
    return new Map(Object.entries(found).map(([authority, tokens]) =>
      [authority, tokens.map(({ secret, ...options }) => new SecretToken(secret, options))]));
  }

  /** Compare the manifest with the observations. `diagnostics` contains the reads that failed. */
  preview() {
    if (this.target.drivers !== undefined) {
      const result = this.client._request("estate_preview_drivers", this._input());
      return {
        steps: result.steps.map(estateStep),
        diagnostics: result.diagnostics.map(({ id, code, message, class: classification, delivery }) => ({
          id: new EstateObjectId(id), code, message, classification, delivery,
        })),
      };
    }
    const { manifest, observed } = this._input();
    const steps = this.client._request("estate_preview", { manifest, observed });
    return { steps: steps.map(estateStep), diagnostics: [] };
  }

  /** Report if the deployment can start, and the reason for each blocker. */
  check() {
    const { ready, blockers } = this.client._request(
      this.target.drivers === undefined ? "estate_check_fixture" : "estate_check_deployment", this._input(),
    );
    return {
      ready, blockers: blockers.map(({ id, reason }) => ({ id: id === null ? null : new EstateObjectId(id), reason })),
    };
  }

  /**
   * Deploy to an isolated fixture. With connected drivers, the call fails with code
   * `deployment_blocked`, because an estate does not write to a device.
   */
  deploy() {
    return deploymentOutcome(this.client._request(
      this.target.drivers === undefined ? "estate_deploy_fixture" : "estate_deploy", this._input(),
    ));
  }

  /** Apply and compensate against an isolated fixture. Connected drivers cause a TypeError. */
  rehearse() {
    if (this.target.drivers !== undefined) throw new TypeError("rehearsal requires a fixture");
    return deploymentOutcome(this.client._request("estate_rehearse", this._input()));
  }
}

export function manifestInput(manifest) {
  return {
    ...manifest,
    sites: manifest.sites.map(({ name, listener, dnsMember, dns_member }) => ({
      name, listener, dns_member: dnsMember ?? dns_member,
    })),
  };
}
