// SPDX-License-Identifier: MIT

import { ManagementClient } from "./management.mjs";

const driverCapabilities = Object.freeze({
  archive: "read-only",
  rest: "native-host-required",
  tmsh: "native-host-required",
});

/** Rejection from the browser's offline binding. */
export class BrowserBindingError extends Error {
  /** @param {string} code Protocol error code. @param {string} message Diagnostic. */
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

/**
 * Bind a client to the invoke export of an initialised WebAssembly module.
 * @param {function(string): string} invoke Generated wasm-bindgen export.
 */
export function createBrowserClient(invoke) {
  const client = new ManagementClient((operation, input) => {
    const response = JSON.parse(invoke(JSON.stringify({ version: 1, operation, input })));
    if (response?.version !== 1 || typeof response !== "object"
        || Object.hasOwn(response, "result") === Object.hasOwn(response, "error")) {
      throw new Error("Invalid BIG-IP response envelope");
    }
    if (Object.hasOwn(response, "error")) {
      throw new BrowserBindingError(response.error.code, response.error.message);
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
    parseRuleTiming: client.parseRuleTiming.bind(client),
    replay: client.replay.bind(client),
    disassemble: client.disassemble.bind(client),
    archive(reader, { authority = "snapshot" } = {}) {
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
