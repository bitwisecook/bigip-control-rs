// SPDX-License-Identifier: MIT

import type { JsonValue, ObjectPath } from "../model/index.mjs";
import type { SecretToken } from "../secret/index.mjs";
import type { DeviceIdentity } from "../profile/index.mjs";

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
  /** `settings` has the other fields that the Declarative API accepts for an application. */
  constructor(application: string | ObjectPath, resources: readonly DeclaredResource[], settings?: Record<string, JsonValue>);
  readonly application: ObjectPath;
  readonly resources: readonly DeclaredResource[];
  readonly settings: Readonly<Record<string, JsonValue>>;
  /** Plan a creation (no `previous`), a replacement, or a deletion (no `desired`). No I/O. */
  static plan(declarations: { previous?: Declaration | null; desired?: Declaration | null }): DeclaredPlan;
  /** Compare this with the JSON body of a response that you saved. No I/O. */
  compare(response: object): ComparedApplication;
  /** The form that the device accepts. */
  toJSON(): object;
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

/**
 * Difference between two declarations of one application. `Declaration.plan` makes it. It does not prove that a device
 * will accept the desired declaration. For the plan that goes back, exchange the two declarations.
 */
export class DeclaredPlan {
  private constructor();
  readonly application: ObjectPath;
  readonly action: DeclaredAction;
  /** The desired objects in their order, and then the objects to remove. */
  readonly changes: readonly DeclaredChange[];
  readonly previous: Declaration | null;
  readonly desired: Declaration | null;
  /**
   * Run the plan on a device in memory, with the requests and checks of a real one. No I/O. The device has `current`, or
   * the previous declaration of the plan. It accepts every declaration, so this does not prove that a BIG-IP device does
   * the same. `refuse` makes the device refuse the change. `lose_response` makes the change and loses its response. A
   * failure includes its outcome in `BindingError.detail`.
   */
  rehearse(options?: {
    current?: Declaration | null | undefined;
    fault?: "refuse" | "lose_response" | null | undefined;
  }): AppliedDeclaration;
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
