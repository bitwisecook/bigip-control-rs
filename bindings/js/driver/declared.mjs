// SPDX-License-Identifier: MIT

// The Declarative API driver. The package exports it through driver/index.mjs.

import { offline } from "../adaptor/call.mjs";
import { frozen, optionsOf } from "../internal.mjs";
import { ObjectPath } from "../model/_values.mjs";
import { argumentError } from "../adaptor/errors.mjs";

export function declaredPath(application) {
  const path = new ObjectPath(String(application));
  if (path.folder.parent !== null) throw argumentError(`${path} is not an application path such as /Common/shop`);
  return path;
}

/**
 * All the objects of one application of the BIG-IP 21.1 Declarative API.
 *
 * A resource has a REST `kind`, such as `tm:ltm:pool`, and `properties` with the `name` of the object,
 * without a path, and its other REST properties. A field for a secret, such as `password`, contains a token
 * such as `{secret: "name"}` and not a value.
 */
export class Declaration {
  /**
   * @param {string|ObjectPath} application Path of the application, such as `/Common/shop`.
   * @param {Array<{kind: string, properties: object}>} resources Objects of the application. An object can also
   * have `fromData` and `serviceDiscovery`.
   * @param {object} [settings] Other fields that the Declarative API accepts for an application.
   */
  constructor(application, resources, settings = {}) {
    const reserved = ["name", "partition", "resources"].find(name => Object.hasOwn(settings, name));
    if (reserved) throw argumentError(`${reserved} is not a setting`);
    /**
     * @type {ObjectPath}
     * @readonly
     */
    this.application = declaredPath(application);
    /**
     * @type {ReadonlyArray<{kind: string, properties: object}>}
     * @readonly
     */
    this.resources = Object.freeze([...resources]);
    /**
     * @type {object}
     * @readonly
     */
    this.settings = Object.freeze({ ...settings });
    Object.freeze(this);
  }

  /**
   * Plans a creation (no `previous`), a replacement, or a deletion (no `desired`). No I/O.
   * @param {object} declarations Declarations of one application, with the same settings.
   * @param {Declaration|null} [declarations.previous] Declaration that made the application.
   * @param {Declaration|null} [declarations.desired] Declaration that the plan applies.
   * @returns {DeclaredPlan}
   * @throws {BigipError} If a declaration is not valid, or the two do not make a plan.
   */
  static plan({ previous = null, desired = null }) {
    return new DeclaredPlan(offline("declared_plan", { previous, desired }), previous, desired);
  }

  /**
   * Compares this with a response for its application that you saved. No I/O.
   * @param {object} response JSON body of the response.
   * @returns {ComparedApplication}
   * @throws {BigipError} If the declaration is not valid, or the response is not for its application.
   */
  compare(response) {
    const { application, comparison } = offline("declared_compare", { declaration: this, response });
    return frozen({ application: observedApplication(application), comparison: declaredComparison(comparison) });
  }

  /** The form that the device accepts. */
  toJSON() {
    const { partition, name } = this.application;
    return { ...this.settings, name, partition, resources: this.resources };
  }
}

/**
 * What a plan does to one object.
 * @typedef {object} DeclaredChange
 * @property {string} kind REST kind.
 * @property {string} name Name of the object.
 * @property {"add"|"update"|"remove"|"keep"} action Change of the object.
 * @property {string[]} properties Names of the properties that an update changes.
 */

/**
 * Difference between two declarations of one application. `Declaration.plan` makes it. It does not prove that a device
 * will accept the desired declaration. For the plan that goes back, exchange the two declarations.
 */
export class DeclaredPlan {
  constructor({ application, action, changes }, previous, desired) {
    /**
     * Path of the application.
     * @type {ObjectPath}
     * @readonly
     */
    this.application = new ObjectPath(application);
    /**
     * Request of the plan. `unchanged` sends none.
     * @type {"create"|"replace"|"delete"|"unchanged"}
     * @readonly
     */
    this.action = action;
    /**
     * The desired objects in their order, and then the objects to remove.
     * @type {ReadonlyArray<DeclaredChange>}
     * @readonly
     */
    this.changes = frozen(changes);
    /**
     * Declaration that made the application.
     * @type {Declaration|null}
     * @readonly
     */
    this.previous = previous;
    /**
     * Declaration that the plan applies.
     * @type {Declaration|null}
     * @readonly
     */
    this.desired = desired;
    Object.freeze(this);
  }

  /**
   * Runs the plan on a device in memory, with the requests and checks of a real one. No I/O. The device accepts every
   * declaration, so this does not prove that a BIG-IP device does the same.
   * @param {object} [options] State of the device.
   * @param {Declaration|null} [options.current] Application on the device. The default is the previous
   * declaration of the plan.
   * @param {"refuse"|"lose_response"|null} [options.fault] `refuse` makes the device refuse the change.
   * `lose_response` makes the change and loses its response.
   * @returns {AppliedDeclaration}
   * @throws {BigipError} With the rehearsal outcome in its detail.
   */
  rehearse(options) {
    const { current = null, fault = null } = optionsOf(options, ["current", "fault"]);
    const { previous, desired } = this;
    const { device, application, action, comparison } =
      offline("declared_rehearse", { previous, desired, current, fault });
    return frozen({
      device, application: new ObjectPath(application), action, comparison: declaredComparison(comparison),
    });
  }
}

/**
 * Paths of the applications, and the device that reported them.
 * @typedef {object} DeclaredApplications
 * @property {DeviceIdentity} device Device identity.
 * @property {ObjectPath[]} applications Paths of the applications.
 */

/**
 * An application as the device reports it now, and not the declaration that made it. It shows a later change
 * to an object, and can include objects that the device made.
 * @typedef {object} ObservedApplication
 * @property {ObjectPath} application Path of the application.
 * @property {Array<{kind: string, path: ObjectPath, properties: object}>} resources Objects. Their properties
 * include defaults and read-only fields.
 * @property {object} settings Other fields that the device reports for the application.
 * @property {boolean} incomplete True if the device could not list the objects, and the driver read only the
 * declared objects.
 */

/**
 * One application and the device that reported it.
 * @typedef {object} DeclaredApplicationRead
 * @property {DeviceIdentity} device Device identity.
 * @property {ObservedApplication|null} application Application, or null if it does not exist.
 */

/**
 * Difference between a declaration and what the device reports.
 * @typedef {object} DeclaredComparison
 * @property {Array<{kind: string, name: string}>} missing Declared objects that the device does not report.
 * @property {Array<{kind: string, name: string}>} unexpected Reported objects that are not in the
 * declaration. The device makes some objects itself, for example a node for a pool member.
 * @property {Array<{kind: string, name: string, property: string,
 * doubt: "not_reported"|"different"|"additional"|"kept"}>} unconfirmed Declared properties that the read did
 * not confirm. The device ignores a property that it does not know, and then does not report it. `kept` means
 * that the replacement omits the property, and the read still has the previous value.
 * @property {boolean} incomplete True if the device could not list the objects. Then `unexpected` is empty, but
 * other objects can exist.
 * @property {boolean} confirmed True if the read confirmed all the declaration and the device listed no other object.
 */

/**
 * Why a plan cannot run now.
 * @typedef {object} DeclaredBlocker
 * @property {"unqualified"|"exists"|"absent"|"missing_partition"|"missing_resource"|"secret"|"other_writers"} reason Reason.
 * `unqualified` means that no test has proved a write on this device and build. `other_writers` means that the
 * options did not have `onlyWriter`. `secret` means that an object
 * uses a secret, and the driver cannot get its value.
 * @property {string} message Message for a person.
 * @property {string|null} partition Partition, for `missing_partition`.
 * @property {{kind: string, name: string}|null} resource Object, for `missing_resource` and `secret`.
 */

/**
 * What prevents a plan on a device.
 * @typedef {object} DeclaredCheck
 * @property {DeviceIdentity} device Device identity.
 * @property {boolean} ready True if nothing prevents the plan.
 * @property {DeclaredBlocker[]} blockers Reasons that prevent the plan.
 * @property {DeclaredComparison|null} comparison The previous declaration and the current application, or null
 * if one of them does not exist.
 */

/**
 * A change that the device accepted.
 * @typedef {object} AppliedDeclaration
 * @property {DeviceIdentity} device Device identity.
 * @property {ObjectPath} application Path of the application.
 * @property {"create"|"replace"|"delete"|"unchanged"} action Request of the plan.
 * @property {DeclaredComparison|null} comparison The desired declaration and the application after the
 * request, or null after a deletion. Look at `unconfirmed` before you depend on a value.
 */

/**
 * An application from a saved response, and its difference from a declaration.
 * @typedef {object} ComparedApplication
 * @property {ObservedApplication} application Application in the response.
 * @property {DeclaredComparison} comparison The declaration and the application.
 */

/**
 * `detail` of the error for a declaration or a plan that is not valid. It also has the string fields that the
 * reason refers to, for example `kind`, `name` and `property`. It never has the value of a secret.
 * @typedef {object} DeclarationFailure
 * @property {"path"|"kind"|"response_kind"|"properties"|"name"|"read_only"|"partition"|"secret"|"duplicate"
 * |"setting"|"no_declaration"|"applications"|"settings"|"no_resources"} reason Reason.
 */

/**
 * `detail` of the error for a change that did not run, or with a result that is not known.
 * @typedef {object} ApplyFailure
 * @property {"blocked"|"refused"|"uncertain"|"not_sent"} outcome `refused` means that a read shows the same
 * application. After `uncertain`, read the application before you do anything else.
 * @property {"not-sent"|"maybe-delivered"|"answered"} delivery How far the request came.
 * @property {string} [application] Path of the application. `not_sent` does not have it.
 * @property {DeclaredBlocker[]} [blockers] Reasons that prevent the plan, for `blocked`.
 * @property {object|null} [observed] Application after the change, for `uncertain`. It is null if the
 * application does not exist or the read failed. Its paths are strings.
 */

/**
 * Fields of an error from an operation on a declared application.
 * @typedef {DeclarationFailure|ApplyFailure} DeclaredFailure
 */

export function declaredComparison(comparison) {
  if (comparison === null) return null;
  const { missing, unexpected, unconfirmed, incomplete } = comparison;
  const confirmed = !(incomplete || missing.length + unexpected.length + unconfirmed.length);
  return { missing, unexpected, unconfirmed, incomplete, confirmed };
}

export function observedApplication(observed) {
  if (observed === null) return null;
  return {
    application: new ObjectPath(observed.application),
    resources: observed.resources.map(({ kind, path, properties }) => ({ kind, path: new ObjectPath(path), properties })),
    settings: observed.settings,
    incomplete: observed.incomplete,
  };
}
