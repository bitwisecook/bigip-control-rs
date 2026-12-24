// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The applications on a device.

import type { Key } from "../adaptor/key.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import type { SecretToken } from "../secret/index.mjs";

/** A value in a document. */
export type DocumentValue =
  | null | boolean | number | string | readonly DocumentValue[] | { readonly [name: string]: DocumentValue };

/** Who writes an object. Without a word in the document, a component is `managed` and a bridge is `borrowed`. */
export type Management = "managed" | "borrowed" | "observe-only" | "static-reference";

/** An entry in an object of the device that joins two components, such as a data group. */
export interface Bridge {
  /** The component at the other end. */
  readonly to: string;
  /** The kind of the object between the ends. */
  readonly through: string;
  /** The path of the object that holds the entry. */
  readonly name: string;
  /** The name of the entry. The default is the path of `to`. */
  readonly entry?: string;
  readonly management?: Management;
  readonly spec?: { readonly [field: string]: DocumentValue };
  readonly member?: { readonly [field: string]: DocumentValue };
}

/** One component of a document. The names are those of the document, so the same object is valid YAML. */
export interface Component {
  readonly kind: string;
  readonly role?: string;
  readonly name?: string;
  readonly management?: Management;
  readonly for_each?: readonly string[];
  /** The fields of the object. The core checks them. */
  readonly spec?: { readonly [field: string]: DocumentValue };
  /** The components that each slot uses. */
  readonly uses?: { readonly [slot: string]: string | readonly string[] };
  readonly document?: { readonly artifact: string; readonly format: string };
  readonly bridges?: readonly Bridge[];
}

/** The values over which a component repeats: a list, or a label of the placement or of the inventory. */
export type Dimension =
  | { readonly values: readonly string[] }
  | { readonly from: "placement" | "inventory"; readonly label?: string };

/** The parts of a document that are not components. */
export interface DocumentHeader {
  readonly version: 1;
  readonly application: string;
  readonly owner: string;
  /** The version of each pack that gives composite kinds. */
  readonly packs?: { readonly [pack: string]: number };
  readonly dimensions?: { readonly [name: string]: Dimension };
}

type Components = { readonly [name: string]: Component };
type NameIn<C> = Extract<keyof C, string>;
type RoleIn<C> = C extends { readonly [name: string]: infer Item }
  ? Item extends { readonly role: infer R extends string } ? R : never : never;
/** The links of each component, which can name only a component of the same document. */
type Linked<C> = {
  readonly [Name in keyof C]: {
    readonly uses?: { readonly [slot: string]: NameIn<C> | readonly NameIn<C>[] };
    readonly bridges?: readonly { readonly to: NameIn<C> }[];
  };
};

declare const roles: unique symbol;

/** A document. `Role` has the roles that a placement must bind. */
export interface WorkloadDocument<Role extends string = string> extends DocumentHeader {
  readonly components: Components;
  /** For the compiler only. No document has it. */
  readonly [roles]?: Role;
}

/**
 * Gives a document its types. It returns its argument and does no I/O. The compiler then knows each role, and refuses a
 * link to a component that the document does not have.
 *
 * @example
 * ```ts
 * const shop = defineWorkload({
 *   version: 1, application: "shop", owner: "payments",
 *   components: {
 *     listener: { kind: "ltm/virtual", role: "edge", name: "/P/shop", uses: { "default-pool": "service" } },
 *     service: { kind: "ltm/pool", role: "edge", name: "/P/shop_pool" },
 *   },
 * });
 * const draft = device.workloads.native(shop, { placement: { edge: "east-a" }, requestId: "change-1" });
 * ```
 */
export function defineWorkload<const C extends Components>(
  document: DocumentHeader & { readonly components: C & Linked<C> },
): WorkloadDocument<RoleIn<C>>;

/** The authority of each role. */
export type Placement<Role extends string = string> = { readonly [R in Role]: string };

/** The state that the device gives for one object. Only an unknown state has a reason in `noStatus`. */
export type ObjectStatus = {
  readonly key: Key;
  /** The words of the device, or null. */
  readonly availability: string | null;
  readonly enabled: string | null;
  readonly reason: string | null;
} & (
  | { readonly state: "available" | "offline" | "absent"; readonly noStatus: null }
  | { readonly state: "unknown"; readonly noStatus: "unsupported" | "denied" | "not-reported" | "other" }
);

/** An iApp service and the template that a person reviewed. */
export interface IappChange extends RequestIdentity {
  /** The path of the service, such as `/Common/shop`. */
  name: string;
  /** The path and the generation of the template. */
  template: { name: string; generation: number | bigint };
  /** The token of the parameters. The resolver of the providers gives the value. */
  parameters: SecretToken;
  owner: string;
}

/** The drafts of `device.workloads`, with the `Draft` of the entry. */
export interface WorkloadDrafts<D> {
  /** Drafts a native document: an object from `defineWorkload`, or YAML or JSON text. No I/O. */
  native<Role extends string>(
    document: WorkloadDocument<Role> | string, options: RequestIdentity & { placement: Placement<NoInfer<Role>> },
  ): D;

  /** Drafts an application of the Declarative API from JSON text. No I/O. */
  declared(document: string, options: RequestIdentity & { owner: string }): D;
  /** Drafts the deletion of an application of the Declarative API, such as `/Common/shop`. It has no inverse. */
  retireDeclared(path: string, options: RequestIdentity & { owner: string }): D;

  /** Drafts an iApp service from a template that a person reviewed. */
  createIapp(change: IappChange): D;
  /** Drafts new parameters for an iApp service. */
  reconfigureIapp(change: IappChange): D;
  /** Drafts the deletion of an iApp service. It has no inverse. */
  retireIapp(change: RequestIdentity & { name: string; owner: string }): D;

  /** Drafts an iApps LX block, not bound, from a template that a person reviewed. */
  createIappLx(change: RequestIdentity & {
    name: string; template: { id: string; generation: number | bigint }; inputs: SecretToken; owner: string;
  }): D;
  /** Drafts new inputs for an iApps LX block. */
  updateIappLx(change: RequestIdentity & { block: string; inputs: SecretToken; owner: string }): D;
  /** Drafts a step of an iApps LX block. */
  setIappLx(change: RequestIdentity & {
    block: string; action: "activate" | "deactivate" | "delete"; owner: string;
  }): D;
}

/** The applications on a device, from `device.workloads`. */
export interface Workloads extends WorkloadDrafts<Draft> {
  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  status<Role extends string>(
    document: WorkloadDocument<Role> | string, options: { placement: Placement<NoInfer<Role>> } & WaitOptions,
  ): Promise<readonly ObjectStatus[]>;
}
