// SPDX-License-Identifier: MIT

import { deprecated, frozen } from "./internal.mjs";
import { Endpoint } from "./model/index.mjs";
import { restBinding } from "./driver/rest.mjs";
import { RestDriver, TmshDriver } from "./transport/transport.mjs";
import { appliedDeclaration, declaredComparison, declaredPlan, observedApplication } from "./driver/declared.mjs";
import { Adaptor, monitorPolicy } from "./adaptor/adaptor.mjs";
import { SecretMap } from "./secret/secret.mjs";
import { DecodedBytecode, hex, ruleTiming } from "./profile/profile.mjs";
import { Estate, manifestInput } from "./estate/estate.mjs";
import { releasePlan } from "./application/application.mjs";

/** Client that sends each operation to the shared Rust library. */
export class ManagementClient {
  /** `request` must be synchronous and must return the result without its envelope. */
  constructor(request) { this._request = request; }

  /** Encode a v21 route template, path parameters and query as a request target. This opens no connection. */
  restRequestTarget(template, parameters = [], query = {}) {
    return this._request("rest_bind", restBinding(template, parameters, query));
  }

  /**
   * Bind a driver to one configuration authority.
   * @deprecated Use `Adaptor.open(profiles)`, then `adaptor.device(authority)` and `device.load`. This goes in the
   * next minor version. A `RestDriver` or a `TmshDriver` of the library gives no warning yet, because the front door
   * has no profile for them.
   */
  adaptor(options) {
    if (!(options?.driver instanceof RestDriver || options?.driver instanceof TmshDriver)) {
      deprecated("createClient().adaptor({…})", "Adaptor.open(profiles), adaptor.device(authority) and device.load");
    }
    return new Adaptor(this, options);
  }

  /** Parse a BIG-IP address with an optional route domain and port. */
  endpoint(source) { return new Endpoint(source, this._request("endpoint_parse", source)); }

  /** Parse a list of endpoints in one request, because on Node.js each request starts a process. */
  endpoints(sources) {
    if (!sources.length) return [];
    return this._request("endpoint_parse", sources).map((fields, index) => new Endpoint(sources[index], fields));
  }

  /** Parse a monitor expression. `monitors` contains qualified object paths. */
  monitorPolicy(expression) { return monitorPolicy(this._request("monitor_policy", expression)); }

  /**
   * Read the secret map of an agent.
   * @param {string|object} source TOML text, or an object with the same fields.
   * @returns {SecretMap}
   * @throws {BindingError} If the map is not correct. The message does not repeat the text, because the text can
   * have a secret in the wrong place.
   */
  secretMap(source) { return new SecretMap(this, source); }

  /** Bind a manifest to drivers or to an isolated fixture. */
  estate(manifest, target) { return new Estate(this, manifest, target); }

  /** Plan the traffic stages of a blue/green or canary release. This changes no device. */
  planRelease(release) {
    return releasePlan(this._request("application_plan", {
      topology: manifestInput(release.topology), blue_revision: release.blueRevision ?? release.blue_revision,
      green_revision: release.greenRevision ?? release.green_revision, ingress: release.ingress, rollout: release.rollout,
    }));
  }

  /**
   * Plan a creation (no `previous`), a replacement, or a deletion (no `desired`). This opens no connection.
   * @param {object} declarations Declarations of one application, with the same settings.
   * @param {Declaration} [declarations.previous] Declaration that made the application.
   * @param {Declaration} [declarations.desired] Declaration that the plan applies.
   * @returns {DeclaredPlan}
   * @throws {BindingError} If a declaration is not valid, or the two do not make a plan.
   */
  planDeclared(declarations) { return declaredPlan(this, declarations); }

  /**
   * Compare a declaration with a response for its application that you saved. This opens no connection.
   * @param {Declaration} declaration Declaration of the application.
   * @param {object} response JSON body of the response.
   * @returns {ComparedApplication}
   * @throws {BindingError} If the declaration is not valid, or the response is not for its application.
   */
  compareDeclared(declaration, response) {
    const { application, comparison } = this._request("declared_compare", { declaration, response });
    return frozen({ application: observedApplication(application), comparison: declaredComparison(comparison) });
  }

  /**
   * Run a plan on a device in memory, with the requests and checks of a real one. This opens no connection.
   * The device accepts every declaration, so this does not prove that a BIG-IP device does the same.
   * @param {DeclaredPlan} plan Plan from `planDeclared`.
   * @param {object} [options] State of the device.
   * @param {Declaration|null} [options.current] Application on the device. The default is the previous
   * declaration of the plan.
   * @param {"refuse"|"lose_response"|null} [options.fault] `refuse` makes the device refuse the change.
   * `lose_response` makes the change and loses its response.
   * @returns {AppliedDeclaration}
   * @throws {BindingError} As `Adaptor.applyDeclared` does.
   */
  rehearseDeclared({ previous, desired }, { current = null, fault = null } = {}) {
    return appliedDeclaration(this._request("declared_rehearse", { previous, desired, current, fault }));
  }

  /**
   * Decode the JSON body of a saved rule stats response. Give the original text,
   * because `JSON.parse` loses digits of large counters.
   * @param {string} rule Qualified rule path.
   * @param {string} document Original JSON text.
   * @returns {RuleTiming} Event rows with bigint counters.
   */
  parseRuleTiming(rule, document) {
    return ruleTiming(this._request("profile_timing_decode", { rule, document }));
  }

  /** Replay captured profiler records. Counters and raw times are bigint, so that no digits are lost. */
  replay(capture) {
    const report = this._request("profile_replay", {
      virtual_path: capture.virtualPath, rule: capture.rule, event: capture.event,
      records: capture.records, newest_first: capture.newestFirst,
    });
    const stackCounts = rows => rows.map(({ stack, count }) => ({ stack, count: BigInt(count) }));
    return {
      frames: report.frames.map(row => ({
        frame: row.frame, subject: row.subject, parent: row.parent, firstLine: row.first_line,
        lastLine: row.last_line, flow: row.flow, tmm: row.tmm,
        firstRawTime: BigInt(row.first_raw_time),
        lastRawTime: row.last_raw_time === null ? null : BigInt(row.last_raw_time),
      })),
      instructions: report.instructions,
      commandStacks: stackCounts(report.command_stacks),
      opcodeStacks: stackCounts(report.opcode_stacks),
      malformedLines: report.malformed_lines, incompleteEvents: report.incomplete_events,
      unattributedRecords: report.unattributed_records, captureNotices: report.capture_notices,
    };
  }

  /** Decode bytecode and link instructions to source ranges and branch targets. */
  disassemble(bytecode) {
    const encoded = this._request("profile_disassemble", {
      code_hex: hex(bytecode.code), source_hex: hex(bytecode.source),
      command_count: bytecode.commandCount, command_map_hex: hex(bytecode.commandMap),
      command_map_offsets: bytecode.commandMapOffsets, literal_hex: bytecode.literals?.map(hex),
    });
    return new DecodedBytecode(encoded);
  }
}
