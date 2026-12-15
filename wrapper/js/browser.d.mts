// SPDX-License-Identifier: MIT

import type { DesiredManifest, Estate, EstateTarget, ManagementClient } from "./management.mjs";

/** Rejection from the browser's offline binding. */
export class BrowserBindingError extends Error {
  constructor(code: string, message: string);
  readonly code: string;
}

/** Capabilities available without an appliance connection. */
export interface BrowserClient extends Pick<ManagementClient,
  "endpoint" | "endpoints" | "monitorPolicy" | "planRelease" | "replay" | "disassemble"> {
  /** Build a transaction over caller-supplied fixture observations. */
  estate(manifest: DesiredManifest, target?: Exclude<EstateTarget, { drivers: unknown }>): Estate;
}

/** Wrap the invoke export after initialising the generated browser module. */
export function createBrowserClient(invoke: (request: string) => string): BrowserClient;
