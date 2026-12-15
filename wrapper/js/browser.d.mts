// SPDX-License-Identifier: MIT

import type { Adaptor, DesiredManifest, Endpoint, Estate, EstateTarget, ManagementClient } from "./management.mjs";

/** Rejection from the browser's offline binding. */
export class BrowserBindingError extends Error {
  constructor(code: string, message: string);
  readonly code: string;
}

/** Indexed snapshot from the initialised WebAssembly module. */
export interface BrowserArchiveReader {
  observe(request: string): string;
}

/** Managed objects backed by a caller-owned snapshot. */
export interface BrowserArchive extends Omit<Adaptor, "driver" | "route" | "sampleConnections"> {
  readonly driver: BrowserArchiveReader;
}

/** Availability of management drivers in the browser package. */
export interface BrowserDriverCapabilities {
  /** Read an SCF, decrypted UCS or QKView from bytes. */
  readonly archive: "read-only";
  /** Direct iControl REST connections require a native host. */
  readonly rest: "native-host-required";
  /** Remote tmsh commands require a native host. */
  readonly tmsh: "native-host-required";
}

/** Capabilities available without an appliance connection. */
export interface BrowserClient extends Pick<ManagementClient,
  "endpoints" | "restRequestTarget" | "monitorPolicy" | "planRelease" | "parseRuleTiming" | "replay" | "disassemble"> {
  /** Availability of the archive and remote management drivers. */
  readonly driverCapabilities: BrowserDriverCapabilities;

  /** Parse an endpoint using the embedded BIG-IP parser. */
  endpoint(source: string): Endpoint;

  /** Bind an indexed snapshot to a read-only adaptor. */
  archive(reader: BrowserArchiveReader, options?: { authority?: string }): BrowserArchive;

  /** Build a transaction over caller-supplied fixture observations. */
  estate(manifest: DesiredManifest, target?: Exclude<EstateTarget, { drivers: unknown }>): Estate;
}

/** Wrap the invoke export after initialising the generated browser module. */
export function createBrowserClient(invoke: (request: string) => string): BrowserClient;
