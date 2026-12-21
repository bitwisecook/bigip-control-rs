// SPDX-License-Identifier: MIT

import { ManagementClient } from "./client.mjs";
import { statisticsFacet } from "./adaptor/statistics.mjs";

export { Declaration } from "./driver/declared.mjs";
export { SecretError, SecretMap, SecretToken } from "./secret/secret.mjs";

/** Reads a statistics facet from saved tmstat segments and a retained WebAssembly view. */
export function readSavedStatistics(view, kind, segments) {
  return statisticsFacet(view.statistics(kind, segments));
}

const driverCapabilities = Object.freeze({
  archive: "read-only",
  rest: "native-host-required",
  tmsh: "native-host-required",
});

/** The WebAssembly module rejected an operation. */
export class BrowserBindingError extends Error {
  /**
   * @param {string} code Protocol error code.
   * @param {string} message Reason for the rejection.
   * @param {import("./driver/index.mjs").DeclarationFailure|null} [detail] Fields of the error of a declaration.
   * @param {object|null} [record] The error record from WebAssembly.
   */
  constructor(code, message, detail = null, record = null) {
    super(message);
    this.code = code;
    this.detail = detail;
    this.record = record;
  }
}

/**
 * Create a client for an initialised WebAssembly module. It has only offline
 * operations: REST and tmsh connections are possible only from a native host.
 * @param {function(string): string} invoke The `invoke` export of the module.
 */
export function createBrowserClient(invoke) {
  const client = new ManagementClient((operation, input) => {
    const response = JSON.parse(invoke(JSON.stringify({ version: 1, operation, input })));
    if (response?.version !== 1 || typeof response !== "object"
        || Object.hasOwn(response, "result") === Object.hasOwn(response, "error")) {
      throw new Error("Invalid BIG-IP response envelope");
    }
    if (Object.hasOwn(response, "error")) {
      throw new BrowserBindingError(response.error.code, response.error.message, response.error.detail, response.error);
    }
    return response.result;
  });
  return Object.freeze({
    driverCapabilities,
    restRequestTarget: client.restRequestTarget.bind(client),
    endpoint: client.endpoint.bind(client),
    endpoints: client.endpoints.bind(client),
    monitorPolicy: client.monitorPolicy.bind(client),
    planRelease: client.planRelease.bind(client),
    planDeclared: client.planDeclared.bind(client),
    compareDeclared: client.compareDeclared.bind(client),
    secretMap: client.secretMap.bind(client),
    parseRuleTiming: client.parseRuleTiming.bind(client),
    replay: client.replay.bind(client),
    disassemble: client.disassemble.bind(client),
    archive(reader, { authority = "default" } = {}) {
      const archive = new ManagementClient((operation, input) => {
        if (operation === "managed_observe") {
          const { id, fields } = input;
          return JSON.parse(reader.observe(JSON.stringify({ id, fields })));
        }
        return client._request(operation, input);
      });
      return archive.adaptor({ authority, driver: reader });
    },
    estate(manifest, target = {}) {
      if (target.drivers !== undefined) throw new TypeError("The browser estate requires an offline fixture");
      return Object.freeze(client.estate(manifest, Object.freeze({ ...target })));
    },
  });
}
