// SPDX-License-Identifier: MIT

import type { Adaptor, Statistics } from "./adaptor/index.mjs";
import type { NativeRelease, Release, ReleasePlan } from "./application/index.mjs";
import type { ManagementClient } from "./client.mjs";
import type { DeclarationFailure } from "./driver/index.mjs";
import type { DesiredManifest, Estate, EstateTarget, Manifest } from "./estate/index.mjs";
import type { Endpoint } from "./model/index.mjs";

export { Declaration } from "./driver/index.mjs";
export { SecretError, SecretMap, SecretToken } from "./secret/index.mjs";
export type { Statistics, StatisticObject, StatisticSample, StatisticValue } from "./adaptor/device.mjs";

/** Joins saved tmstat segments to a retained configuration view from the WebAssembly module. */
export function readSavedStatistics<Segments>(view: { statistics(kind: string, segments: Segments): string },
                                              kind: string, segments: Segments): Statistics;

/** The WebAssembly module rejected an operation. */
export class BrowserBindingError extends Error {
  constructor(code: string, message: string, detail?: DeclarationFailure | null, record?: object | null);
  readonly code: string;
  /** Fields of the error, or null. Only the operations on declared applications give them. */
  readonly detail: DeclarationFailure | null;
  readonly record: object | null;
}

/** Snapshot reader from the WebAssembly module. The caller must call its `free` method. */
export interface BrowserArchiveReader {
  observe(request: string): string;
}

/** Managed objects that read a snapshot. The objects are valid only until the caller frees the reader. */
export interface BrowserArchive extends Omit<Adaptor, "driver" | "route" | "sampleConnections"
  | "declaredApplications" | "declaredApplication" | "checkDeclared" | "tmsh"
  | "tmshWriter"> {
  readonly driver: BrowserArchiveReader;
}

/** Management drivers that the browser package has. */
export interface BrowserDriverCapabilities {
  /** Reads the bytes of an SCF, a decrypted UCS or a QKView. */
  readonly archive: "read-only";
  /** iControl REST connections are possible only from a native host. */
  readonly rest: "native-host-required";
  /** Remote tmsh commands are possible only from a native host. */
  readonly tmsh: "native-host-required";
}

/** Estate transaction on a fixture that the caller supplies. It has no connected drivers. */
export interface BrowserEstate extends Pick<Estate, "secrets" | "preview" | "check" | "deploy" | "rehearse"> {
  /** Find the secrets that the agent of each authority must supply. */
  secrets(): ReturnType<Estate["secrets"]>;

  /** Preview the ordered object changes. */
  preview(): ReturnType<Estate["preview"]>;

  /** Make sure that the observations are complete and that each change has an inverse. */
  check(): ReturnType<Estate["check"]>;

  /** Apply the changes to the fixture and return the write receipts. */
  deploy(): ReturnType<Estate["deploy"]>;

  /** Apply and compensate against the fixture. */
  rehearse(): ReturnType<Estate["rehearse"]>;
}

/** Operations that are possible without a device connection. */
export interface BrowserClient extends Pick<ManagementClient,
  "endpoints" | "restRequestTarget" | "monitorPolicy" | "planDeclared" | "compareDeclared" | "secretMap" | "parseRuleTiming"
  | "replay" | "disassemble"> {
  /** Management drivers that the browser package has. */
  readonly driverCapabilities: BrowserDriverCapabilities;

  /** Parse a BIG-IP address with an optional route domain and port. */
  endpoint(source: string): Endpoint;

  /** Bind a snapshot reader to a read-only adaptor. The default authority is `default`. */
  archive(reader: BrowserArchiveReader, options?: { authority?: string }): BrowserArchive;

  /** Plan the traffic stages of a native release or of a saved release document. */
  planRelease(release: NativeRelease | Release): ReleasePlan;

  /** Bind a manifest to a fixture. A target with `drivers` causes a TypeError. */
  estate(manifest: DesiredManifest | Manifest, target?: Exclude<EstateTarget, { drivers: unknown }>): BrowserEstate;
}

/** Create a client from the `invoke` export. Initialise the WebAssembly module first. */
export function createBrowserClient(invoke: (request: string) => string): BrowserClient;
