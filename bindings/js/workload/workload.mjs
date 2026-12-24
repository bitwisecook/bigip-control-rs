// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The applications on a device. Each draft has the request ID of the program, so that a new process can find its run.

import { io, native } from "../adaptor/call.mjs";
import { draftOf, needed, tokenOf } from "../adaptor/draft.mjs";
import { keyBrand, keyFrom } from "../adaptor/key.mjs";
import { optionsOf, then } from "../internal.mjs";
import { argumentError } from "../adaptor/errors.mjs";

/**
 * Gives a document its types in TypeScript: the compiler then knows its roles and refuses a link to a component that it
 * does not have. It returns its argument. No I/O.
 */
export function defineWorkload(document) { return document; }

/** The text of a document. The core reads YAML and JSON. */
const textOf = document => typeof document === "string" ? document : JSON.stringify(document);

function templateOf(template, identity) {
  const { [identity]: name, generation } = optionsOf(template, [identity, "generation"], [identity, "generation"]);
  return [String(name), generation];
}

const statusOf = ({ object, state, no_status, availability, enabled, reason }) =>
  Object.freeze({ key: keyFrom(object), state, noStatus: no_status, availability, enabled, reason });

/** The workloads of a device, from `device.workloads`. Each method except `status` gives a `Draft` and does no I/O. */
export class Workloads {
  #device;
  #sync;

  constructor(token, device, sync) {
    if (token !== keyBrand) throw argumentError("use device.workloads");
    this.#device = device;
    this.#sync = sync;
    Object.freeze(this);
  }

  #draft(name, texts, details) { return draftOf(this.#device, this.#sync, name, texts, details); }

  /**
   * Drafts a native document: an object from `defineWorkload`, or YAML or JSON text. `placement` gives the authority of
   * each role.
   */
  native(document, options) {
    const { placement, requestId } = needed(options, "placement");
    return this.#draft("native", [textOf(document), JSON.stringify(placement), requestId]);
  }

  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  status(document, options) {
    const read = io(this.#sync, options, (sync, call) => {
      const { placement } = optionsOf(options, ["placement", sync ? "timeout" : "signal"], ["placement"]);
      return native().deviceWorkloadStatus(sync, call, this.#device, textOf(document), JSON.stringify(placement));
    }, ["placement"]);
    return then(read, json => Object.freeze(JSON.parse(json).map(statusOf)));
  }

  /** Drafts an application of the Declarative API from JSON text. */
  declared(document, options) {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("declared", [document, owner, requestId]);
  }

  /** Drafts the deletion of an application of the Declarative API, such as `/Common/shop`. It has no inverse. */
  retireDeclared(path, options) {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("retireDeclared", [path, owner, requestId]);
  }

  /** Drafts an iApp service from a template that a person reviewed. */
  createIapp(change) { return this.#iapp("createIapp", change); }
  /** Drafts new parameters for an iApp service. */
  reconfigureIapp(change) { return this.#iapp("reconfigureIapp", change); }

  #iapp(method, change) {
    const { name, template, parameters, owner, requestId } =
      needed(change, "name", "template", "parameters", "owner");
    const [path, generation] = templateOf(template, "name");
    return this.#draft(method, [name, path, owner, requestId], { generation, tokens: [tokenOf(parameters, "parameters")] });
  }

  /** Drafts the deletion of an iApp service. It has no inverse. */
  retireIapp(change) {
    const { name, owner, requestId } = needed(change, "name", "owner");
    return this.#draft("retireIapp", [name, owner, requestId]);
  }

  /** Drafts an iApps LX block, not bound, from a template that a person reviewed. */
  createIappLx(change) {
    const { name, template, inputs, owner, requestId } = needed(change, "name", "template", "inputs", "owner");
    const [id, generation] = templateOf(template, "id");
    return this.#draft("createIappLx", [name, id, owner, requestId], { generation, tokens: [tokenOf(inputs, "inputs")] });
  }

  /** Drafts new inputs for an iApps LX block. */
  updateIappLx(change) {
    const { block, inputs, owner, requestId } = needed(change, "block", "inputs", "owner");
    return this.#draft("updateIappLx", [block, owner, requestId], { tokens: [tokenOf(inputs, "inputs")] });
  }

  /** Drafts a step of an iApps LX block: `activate`, `deactivate` or `delete`. */
  setIappLx(change) {
    const { block, action, owner, requestId } = needed(change, "block", "action", "owner");
    return this.#draft("setIappLx", [block, action, owner, requestId]);
  }
}
