// SPDX-License-Identifier: MIT

import type { AppliedDeclaration, ComparedApplication, Declaration, DeclaredPlan, Query } from "./driver/index.mjs";
import type { Endpoint } from "./model/index.mjs";
import type { AnyDriver } from "./transport/index.mjs";
import type { SecretMap, SecretMapFields } from "./secret/index.mjs";
import type { Adaptor, NativeMonitorPolicy } from "./adaptor/index.mjs";
import type { Bytecode, Capture, DecodedBytecode, ReplayReport, RuleTiming } from "./profile/index.mjs";
import type { DesiredManifest, Estate, EstateTarget, Manifest } from "./estate/index.mjs";
import type { NativeRelease, Release, ReleasePlan } from "./application/index.mjs";

/** Client that sends each operation to the shared Rust library. `request` must be synchronous. */
export class ManagementClient {
  /** Encode a v21 route template, path parameters and query as a request target. This opens no connection. */
  restRequestTarget(template: string, parameters?: readonly string[], query?: Query): string;
  constructor(request: (operation: string, input: unknown) => unknown);
  /**
   * Bind a driver to one configuration authority.
   * @deprecated Use `Adaptor.open(profiles)`, then `adaptor.device(authority)` and `device.load`. This goes in the next
   * minor version.
   */
  adaptor<D extends AnyDriver>(options: { authority: string; driver: D }): Adaptor<D>;
  endpoint(source: string): Endpoint;
  endpoints(sources: string[]): Endpoint[];
  monitorPolicy(expression: string): NativeMonitorPolicy;
  /**
   * Read the secret map of an agent from TOML text, or from an object with the same fields. An error does not
   * repeat the text, because the text can have a secret in the wrong place.
   */
  secretMap(source: string | SecretMapFields): SecretMap;
  estate(manifest: DesiredManifest | Manifest, target?: EstateTarget): Estate;
  planRelease(release: NativeRelease | Release): ReleasePlan;
  /** Plan a creation (no `previous`), a replacement, or a deletion (no `desired`). This opens no connection. */
  planDeclared(declarations: { previous?: Declaration | null; desired?: Declaration | null }): DeclaredPlan;
  /** Compare a declaration with the JSON body of a response that you saved. This opens no connection. */
  compareDeclared(declaration: Declaration, response: object): ComparedApplication;
  /**
   * Run a plan on a device in memory, with the requests and checks of a real one. This opens no connection. The
   * device has `current`, or the previous declaration of the plan. It accepts every declaration, so this does not
   * prove that a BIG-IP device does the same. `refuse` makes the device refuse the change. `lose_response` makes the
   * change and loses its response. The errors are the same as those of `Adaptor.applyDeclared`.
   */
  rehearseDeclared(
    plan: DeclaredPlan, options?: { current?: Declaration | null; fault?: "refuse" | "lose_response" | null },
  ): AppliedDeclaration;
  /** Decode a saved rule stats response. Give the original text, because `JSON.parse` loses digits of large counters. */
  parseRuleTiming(rule: string, document: string): RuleTiming;
  replay(capture: Capture): ReplayReport;
  disassemble(bytecode: Bytecode): DecodedBytecode;
}
