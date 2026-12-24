// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The applications on a device. Each draft has a request ID of the program, so that a new process can find its run.

import { native, wait } from "../adaptor/call.mjs";
import type { Start } from "../adaptor/call.mjs";
import { draftsOn, needed, tokenOf } from "../adaptor/draft.mjs";
import type { DraftMaker } from "../adaptor/draft.mjs";
import type { DeviceHandle, RawKey } from "../adaptor/host.mjs";
import { keyFrom } from "../adaptor/key.mjs";
import type { Key } from "../adaptor/key.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import { draftOf } from "../adaptor/transaction.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import { made, neededOf, onlyLibrary, optionsOf } from "../internal.mjs";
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

export type Components = { readonly [name: string]: Component };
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
): WorkloadDocument<RoleIn<C>> {
  return document;
}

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
  /** The token of the parameters. The resolver in `secrets` gives the value. */
  parameters: SecretToken;
  owner: string;
}

/** The text of a document. The core reads YAML and JSON. */
const textOf = (document: unknown): string => (typeof document === "string" ? document : JSON.stringify(document));

interface RawObjectStatus {
  readonly object: RawKey;
  readonly state: string;
  readonly no_status: string | null;
  readonly availability: string | null;
  readonly enabled: string | null;
  readonly reason: string | null;
}

export const statusesOf = (json: string): readonly ObjectStatus[] => Object.freeze(
  (JSON.parse(json) as readonly RawObjectStatus[]).map(({ object, state, no_status, availability, enabled, reason }) =>
    Object.freeze({ key: keyFrom(object), state, noStatus: no_status, availability, enabled, reason }) as ObjectStatus));

/** Starts the read of the state of a native document. */
export function statusRead(
  device: DeviceHandle, document: unknown, options: { placement: unknown }, waits: string,
): Start<string> {
  const { placement } = optionsOf(options, ["placement", waits], ["placement"]);
  return (sync, call) =>
    native().deviceWorkloadStatus(sync, call, device, textOf(document), JSON.stringify(placement));
}

/** The drafts of `device.workloads`, with the `Draft` of the entry. */
export abstract class WorkloadDrafts<D> {
  readonly #draft: DraftMaker<D>;

  /** @internal */
  protected constructor(token: typeof made, draft: DraftMaker<D>) {
    onlyLibrary(token, "use device.workloads");
    this.#draft = draft;
  }

  /** Drafts a native document: an object from `defineWorkload`, or YAML or JSON text. No I/O. */
  native<Role extends string>(
    document: WorkloadDocument<Role> | string, options: RequestIdentity & { placement: Placement<NoInfer<Role>> },
  ): D {
    const { placement, requestId } = needed(options, "placement");
    return this.#draft("native", [textOf(document), JSON.stringify(placement), requestId]);
  }

  /** Drafts an application of the Declarative API from JSON text. No I/O. */
  declared(document: string, options: RequestIdentity & { owner: string }): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("declared", [document, owner, requestId]);
  }

  /** Drafts the deletion of an application of the Declarative API, such as `/Common/shop`. It has no inverse. */
  retireDeclared(path: string, options: RequestIdentity & { owner: string }): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("retireDeclared", [path, owner, requestId]);
  }

  /** Drafts an iApp service from a template that a person reviewed. */
  createIapp(change: IappChange): D { return this.#iapp("createIapp", change); }
  /** Drafts new parameters for an iApp service. */
  reconfigureIapp(change: IappChange): D { return this.#iapp("reconfigureIapp", change); }

  #iapp(method: string, change: IappChange): D {
    const { name, template, parameters, owner, requestId } =
      needed(change, "name", "template", "parameters", "owner");
    const { name: path, generation } = neededOf(template, ["name", "generation"]);
    return this.#draft(method, [name, path, owner, requestId],
      { generation, tokens: [tokenOf(parameters, "parameters")] });
  }

  /** Drafts the deletion of an iApp service. It has no inverse. */
  retireIapp(change: RequestIdentity & { name: string; owner: string }): D {
    const { name, owner, requestId } = needed(change, "name", "owner");
    return this.#draft("retireIapp", [name, owner, requestId]);
  }

  /** Drafts an iApps LX block, not bound, from a template that a person reviewed. */
  createIappLx(change: RequestIdentity & {
    name: string; template: { id: string; generation: number | bigint }; inputs: SecretToken; owner: string;
  }): D {
    const { name, template, inputs, owner, requestId } = needed(change, "name", "template", "inputs", "owner");
    const { id, generation } = neededOf(template, ["id", "generation"]);
    return this.#draft("createIappLx", [name, id, owner, requestId], { generation, tokens: [tokenOf(inputs, "inputs")] });
  }

  /** Drafts new inputs for an iApps LX block. */
  updateIappLx(change: RequestIdentity & { block: string; inputs: SecretToken; owner: string }): D {
    const { block, inputs, owner, requestId } = needed(change, "block", "inputs", "owner");
    return this.#draft("updateIappLx", [block, owner, requestId], { tokens: [tokenOf(inputs, "inputs")] });
  }

  /** Drafts a step of an iApps LX block. */
  setIappLx(change: RequestIdentity & {
    block: string; action: "activate" | "deactivate" | "delete"; owner: string;
  }): D {
    const { block, action, owner, requestId } = needed(change, "block", "action", "owner");
    return this.#draft("setIappLx", [block, action, owner, requestId]);
  }
}

export let workloadsOf: (device: DeviceHandle) => Workloads;

/** The applications on a device, from `device.workloads`. Each method except `status` gives a `Draft` and does no I/O. */
export class Workloads extends WorkloadDrafts<Draft> {
  readonly #device: DeviceHandle;

  static { workloadsOf = device => new Workloads(made, device); }

  private constructor(token: typeof made, device: DeviceHandle) {
    super(token, draftsOn(device, draftOf));
    this.#device = device;
    Object.freeze(this);
  }

  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  async status<Role extends string>(
    document: WorkloadDocument<Role> | string, options: { placement: Placement<NoInfer<Role>> } & WaitOptions,
  ): Promise<readonly ObjectStatus[]> {
    return wait(options, statusRead(this.#device, document, options, "signal"), statusesOf, ["placement"]);
  }
}
