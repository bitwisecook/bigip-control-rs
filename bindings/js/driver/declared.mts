// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The Declarative API of BIG-IP 21.1: the declaration of an application, its plan and its comparison.

import { offline } from "../adaptor/call.mjs";
import { argumentError } from "../adaptor/errors.mjs";
import { frozen, made, onlyLibrary, optionsOf } from "../internal.mjs";
import { ObjectPath } from "../model/_values.mjs";
import type { JsonValue } from "../model/index.mjs";
import type { DeviceIdentity } from "../profile/index.mjs";
import type { SecretToken } from "../secret/index.mjs";

export function declaredPath(application: string | ObjectPath): ObjectPath {
  const path = new ObjectPath(String(application));
  if (path.folder.parent !== null) throw argumentError(`${path} is not an application path such as /Common/shop`);
  return path;
}

/**
 * One object of an application. `properties` has the `name` of the object, without a path, and its other REST
 * properties. A field for a secret, such as `password`, contains a token such as `{secret: "name"}` and not a value.
 */
export interface DeclaredResource {
  /** REST kind, such as `tm:ltm:pool`. */
  readonly kind: string;
  readonly properties: { readonly name: string; readonly [property: string]: JsonValue | SecretToken };
  /** Content of an iRule or a file. */
  readonly fromData?: { readonly [field: string]: JsonValue | SecretToken };
  /** Sources of the members of a pool. */
  readonly serviceDiscovery?: JsonValue | { readonly [field: string]: JsonValue | SecretToken };
}

/** All the objects of one application of the BIG-IP 21.1 Declarative API. */
export class Declaration {
  readonly application: ObjectPath;
  readonly resources: readonly DeclaredResource[];
  readonly settings: Readonly<Record<string, JsonValue>>;

  /** `settings` has the other fields that the Declarative API accepts for an application. */
  constructor(
    application: string | ObjectPath, resources: readonly DeclaredResource[],
    settings: Readonly<Record<string, JsonValue>> = {},
  ) {
    const reserved = ["name", "partition", "resources"].find(name => Object.hasOwn(settings, name));
    if (reserved) throw argumentError(`${reserved} is not a setting`);
    this.application = declaredPath(application);
    this.resources = Object.freeze([...resources]);
    this.settings = Object.freeze({ ...settings });
    Object.freeze(this);
  }

  /** Plan a creation (no `previous`), a replacement, or a deletion (no `desired`). No I/O. */
  static plan({ previous = null, desired = null }: {
    previous?: Declaration | null | undefined; desired?: Declaration | null | undefined;
  }): DeclaredPlan {
    return planOf(offline("declared_plan", { previous, desired }), previous, desired);
  }

  /** Compare this with the JSON body of a response that you saved. No I/O. */
  compare(response: object): ComparedApplication {
    const { application, comparison } = offline<{ application: RawApplication; comparison: RawComparison }>(
      "declared_compare", { declaration: this, response });
    return frozen({ application: observedApplication(application), comparison: declaredComparison(comparison) });
  }

  /** The form that the device accepts. */
  toJSON(): object {
    const { partition, name } = this.application;
    return { ...this.settings, name, partition, resources: this.resources };
  }
}

/** Kind and name of an object in an application. */
export interface DeclaredMember {
  readonly kind: string;
  readonly name: string;
}

/** What a plan does to one object. `properties` are the names of the ones that an update changes. */
export interface DeclaredChange extends DeclaredMember {
  readonly action: "add" | "update" | "remove" | "keep";
  readonly properties: readonly string[];
}

/** Request of a plan. `unchanged` sends no request. */
export type DeclaredAction = "create" | "replace" | "delete" | "unchanged";

interface RawPlan {
  readonly application: string;
  readonly action: DeclaredAction;
  readonly changes: readonly DeclaredChange[];
}

let planOf: (raw: RawPlan, previous: Declaration | null, desired: Declaration | null) => DeclaredPlan;

/**
 * Difference between two declarations of one application. `Declaration.plan` makes it. It does not prove that a device
 * will accept the desired declaration. For the plan that goes back, exchange the two declarations.
 */
export class DeclaredPlan {
  readonly application: ObjectPath;
  readonly action: DeclaredAction;
  /** The desired objects in their order, and then the objects to remove. */
  readonly changes: readonly DeclaredChange[];
  /** Declaration that made the application. */
  readonly previous: Declaration | null;
  /** Declaration that the plan applies. */
  readonly desired: Declaration | null;

  static { planOf = (...parts) => new DeclaredPlan(made, ...parts); }

  private constructor(
    token: typeof made, { application, action, changes }: RawPlan, previous: Declaration | null,
    desired: Declaration | null,
  ) {
    onlyLibrary(token, "use Declaration.plan({ previous, desired })");
    this.application = new ObjectPath(application);
    this.action = action;
    this.changes = frozen(changes);
    this.previous = previous;
    this.desired = desired;
    Object.freeze(this);
  }

  /**
   * Run the plan on a device in memory, with the requests and checks of a real one. No I/O. The device has `current`, or
   * the previous declaration of the plan. It accepts every declaration, so this does not prove that a BIG-IP device does
   * the same. `refuse` makes the device refuse the change. `lose_response` makes the change and loses its response. A
   * failure includes its outcome in `detail` of the error.
   */
  rehearse(options?: {
    current?: Declaration | null | undefined;
    fault?: "refuse" | "lose_response" | null | undefined;
  }): AppliedDeclaration {
    const { current = null, fault = null } = optionsOf(options, ["current", "fault"]);
    const { previous, desired } = this;
    const { device, application, action, comparison } = offline<{
      device: DeviceIdentity; application: string; action: DeclaredAction; comparison: RawComparison | null;
    }>("declared_rehearse", { previous, desired, current, fault });
    return frozen({
      device, application: new ObjectPath(application), action,
      comparison: comparison === null ? null : declaredComparison(comparison),
    });
  }
}

/** Paths of the applications, and the device that reported them. */
export interface DeclaredApplications {
  readonly device: Readonly<DeviceIdentity>;
  readonly applications: readonly ObjectPath[];
}

/** An object that the device reports. Its properties include defaults and read-only fields. */
export interface ObservedResource {
  readonly kind: string;
  readonly path: ObjectPath;
  readonly properties: Readonly<Record<string, JsonValue>>;
}

/**
 * An application as the device reports it now, and not the declaration that made it. It shows a later change to an
 * object, and can include objects that the device made.
 */
export interface ObservedApplication {
  readonly application: ObjectPath;
  readonly resources: readonly ObservedResource[];
  readonly settings: Readonly<Record<string, JsonValue>>;
  /** True if the device could not list the objects, and the driver read only the declared objects. */
  readonly incomplete: boolean;
}

/** One application and the device that reported it. `application` is null if it does not exist. */
export interface DeclaredApplicationRead {
  readonly device: Readonly<DeviceIdentity>;
  readonly application: ObservedApplication | null;
}

/**
 * A declared property that a read did not confirm. `additional` means that the read has all the declared entries and
 * also other entries. `kept` means that the replacement omits the property, and the read still has the previous value.
 * The device ignores a property that it does not know, and then does not report it.
 */
export interface DeclaredUnconfirmed extends DeclaredMember {
  readonly property: string;
  readonly doubt: "not_reported" | "different" | "additional" | "kept";
}

/** Difference between a declaration and what the device reports. */
export interface DeclaredComparison {
  /** Declared objects that the device does not report. */
  readonly missing: readonly DeclaredMember[];
  /** Reported objects that are not in the declaration, for example a node that the device made for a pool member. */
  readonly unexpected: readonly DeclaredMember[];
  readonly unconfirmed: readonly DeclaredUnconfirmed[];
  /** True if the device could not list the objects. Then `unexpected` is empty, but other objects can exist. */
  readonly incomplete: boolean;
  /** True if the read confirmed all the declaration and the device listed no other object. */
  readonly confirmed: boolean;
}

/**
 * Why a plan cannot run now. `unqualified` means that no test has proved a write on this device and build.
 * `other_writers` means that the options did not have `onlyWriter`. `secret`
 * means that an object uses a secret, and the driver cannot get its value.
 */
export interface DeclaredBlocker {
  readonly reason: "unqualified" | "exists" | "absent" | "missing_partition" | "missing_resource" | "secret" | "other_writers";
  readonly message: string;
  /** Partition, for `missing_partition`. */
  readonly partition: string | null;
  /** Object, for `missing_resource` and `secret`. */
  readonly resource: DeclaredMember | null;
}

/** What prevents a plan on a device. */
export interface DeclaredCheck {
  readonly device: Readonly<DeviceIdentity>;
  /** True if nothing prevents the plan. */
  readonly ready: boolean;
  readonly blockers: readonly DeclaredBlocker[];
  /** The previous declaration and the current application, or null if one of them does not exist. */
  readonly comparison: DeclaredComparison | null;
}

/** A change that the device accepted. */
export interface AppliedDeclaration {
  readonly device: Readonly<DeviceIdentity>;
  readonly application: ObjectPath;
  readonly action: DeclaredAction;
  /**
   * The desired declaration and the application after the request, or null after a deletion. Look at `unconfirmed`
   * before you depend on a value.
   */
  readonly comparison: DeclaredComparison | null;
}

/** An application from a saved response, and its difference from a declaration. */
export interface ComparedApplication {
  readonly application: ObservedApplication;
  readonly comparison: DeclaredComparison;
}

/**
 * `detail` of the error for a declaration or a plan that is not valid. It also has the fields that the reason refers
 * to, for example `kind`, `name` and `property`. It never has the value of a secret.
 */
export interface DeclarationFailure {
  readonly reason: "path" | "kind" | "response_kind" | "properties" | "name" | "read_only" | "partition" | "secret"
    | "duplicate" | "setting" | "no_declaration" | "applications" | "settings" | "no_resources";
  readonly outcome?: undefined;
  readonly [field: string]: string | undefined;
}

/**
 * `detail` of the error for a change that did not run, or with a result that is not known. `refused` means that a read
 * shows the same application. After `uncertain`, read the application before you do anything else.
 */
export interface ApplyFailure {
  readonly outcome: "blocked" | "refused" | "uncertain" | "not_sent";
  /** How far the request came. */
  readonly delivery: "not-sent" | "maybe-delivered" | "answered";
  /** Path of the application. `not_sent` does not have it. */
  readonly application?: string;
  /** Reasons that prevent the plan, for `blocked`. */
  readonly blockers?: readonly (Pick<DeclaredBlocker, "reason" | "message"> & Partial<DeclaredBlocker>)[];
  /** The application after `uncertain`, or null if it does not exist or the read failed. */
  readonly observed?: {
    readonly application: string;
    readonly resources: readonly { readonly kind: string; readonly path: string; readonly properties: object }[];
    readonly settings: object;
  } | null;
}

/** Fields of an error from an operation on a declared application. */
export type DeclaredFailure = DeclarationFailure | ApplyFailure;

type RawComparison = Omit<DeclaredComparison, "confirmed">;

interface RawApplication {
  readonly application: string;
  readonly resources: readonly { readonly kind: string; readonly path: string; readonly properties: Record<string, JsonValue> }[];
  readonly settings: Record<string, JsonValue>;
  readonly incomplete: boolean;
}

function declaredComparison({ missing, unexpected, unconfirmed, incomplete }: RawComparison): DeclaredComparison {
  const confirmed = !(incomplete || missing.length + unexpected.length + unconfirmed.length);
  return { missing, unexpected, unconfirmed, incomplete, confirmed };
}

function observedApplication(observed: RawApplication): ObservedApplication {
  return {
    application: new ObjectPath(observed.application),
    resources: observed.resources.map(({ kind, path, properties }) => ({ kind, path: new ObjectPath(path), properties })),
    settings: observed.settings,
    incomplete: observed.incomplete,
  };
}

/** The results of the raw operations of a `RestDriver`. */
export const applicationsOf = (
  { device, applications }: { device: DeviceIdentity; applications: readonly string[] },
): DeclaredApplications => frozen({ device, applications: applications.map(path => new ObjectPath(path)) });

export const readOf = (
  { device, application }: { device: DeviceIdentity; application: RawApplication | null },
): DeclaredApplicationRead =>
  frozen({ device, application: application === null ? null : observedApplication(application) });

export const checkOf = ({ device, ready, comparison, blockers }: {
  device: DeviceIdentity; ready: boolean; comparison: RawComparison | null;
  blockers: readonly (Pick<DeclaredBlocker, "reason" | "message"> & Partial<DeclaredBlocker>)[];
}): DeclaredCheck => frozen({
  device, ready, comparison: comparison === null ? null : declaredComparison(comparison),
  blockers: blockers.map(({ reason, message, partition = null, resource = null }) =>
    ({ reason, message, partition, resource })),
});
