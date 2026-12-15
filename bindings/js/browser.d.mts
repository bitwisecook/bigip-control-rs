// SPDX-License-Identifier: MIT

import type { Manifest, Release } from "./index.mjs";
import type {
  Adaptor, DesiredManifest, Endpoint, Estate, EstateTarget, ManagementClient, NativeRelease, ReleasePlan,
} from "./management.mjs";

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

/** An isolated estate transaction using caller-supplied fixture observations. */
export interface BrowserEstate extends Pick<Estate, "preview" | "check" | "deploy" | "rehearse"> {
  /** Preview the ordered object changes. */
  preview(): ReturnType<Estate["preview"]>;

  /** Preflight the supplied observations and intended inverse changes. */
  check(): ReturnType<Estate["check"]>;

  /** Apply changes to the isolated fixture and return the write receipts. */
  deploy(): ReturnType<Estate["deploy"]>;

  /** Exercise apply and compensation against the isolated fixture. */
  rehearse(): ReturnType<Estate["rehearse"]>;
}

/** Capabilities available without an appliance connection. */
export interface BrowserClient extends Pick<ManagementClient,
  "endpoints" | "restRequestTarget" | "monitorPolicy" | "parseRuleTiming" | "replay" | "disassemble"> {
  /** Availability of the archive and remote management drivers. */
  readonly driverCapabilities: BrowserDriverCapabilities;

  /** Parse an endpoint using the embedded BIG-IP parser. */
  endpoint(source: string): Endpoint;

  /** Bind an indexed snapshot to a read-only adaptor. */
  archive(reader: BrowserArchiveReader, options?: { authority?: string }): BrowserArchive;

  /** Plan traffic changes from a native release or a saved release document. */
  planRelease(release: NativeRelease | Release): ReleasePlan;

  /** Build a transaction over caller-supplied fixture observations. */
  estate(manifest: DesiredManifest | Manifest, target?: Exclude<EstateTarget, { drivers: unknown }>): BrowserEstate;
}

/** Wrap the invoke export after initialising the generated browser module. */
export function createBrowserClient(invoke: (request: string) => string): BrowserClient;
