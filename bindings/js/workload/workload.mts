// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The applications on a device. Each draft has a request ID of the program, so that a new process can find its run.

import { fastHandle, fastOf } from "../adaptor/as3.mjs";
import type { FastApplication } from "../adaptor/as3.mjs";
import { native, unwrap, wait } from "../adaptor/call.mjs";
import type { Start } from "../adaptor/call.mjs";
import { draftsOn, needed, tokenOf } from "../adaptor/draft.mjs";
import type { DraftMaker } from "../adaptor/draft.mjs";
import type { DeviceHandle, RawDraft, RawFastApplication, RawKey } from "../adaptor/host.mjs";
import { keyFrom } from "../adaptor/key.mjs";
import type { Key } from "../adaptor/key.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import { draftOf } from "../adaptor/transaction.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import type { AdcJson, As3Json } from "../document/as3.mjs";
import type { Application, ApplicationJson } from "../document/declarativeApi.mjs";
import type { Document } from "../document/index.mjs";
import { made, neededOf, onlyLibrary, optionsOf, textOf } from "../internal.mjs";
import type { KindName } from "../model/_catalogue.mjs";
import type { Components } from "../model/_components/index.mjs";
import type { SecretToken } from "../secret/index.mjs";
import type { Scope, Word } from "./_values.mjs";

/** A value in a document. */
export type DocumentValue =
  | null | boolean | number | string | SecretToken | readonly DocumentValue[] | { readonly [name: string]: DocumentValue };

/** Who writes an object. Without a word in the document, a component is `managed` and a bridge is `borrowed`. */
export type Management = "managed" | "borrowed" | "observe-only" | "static-reference";

/** What a component of the kind can state. */
type Facts<K, S extends Scope> = K extends keyof Components<S> ? Components<S>[K] : never;
type Part<F, Name extends string> = F extends { readonly [N in Name]: infer T } ? T : never;

/**
 * The fields of a component of a kind that a document can write, by their names in the document, such as
 * `ComponentSpec<"ltm/pool">`.
 */
export type ComponentSpec<K extends ComponentKind, S extends Scope = Scope> = Part<Facts<K, S>, "spec">;
/** The links of a component of a kind that a document can write. Each one takes the components of the right kinds. */
export type ComponentUses<K extends ComponentKind, S extends Scope = Scope> = Part<Facts<K, S>, "uses">;
/** An entry that joins a DNS pool or a virtual server and a component at the other end. */
export type ComponentBridge<K extends "ltm/virtual" | Extract<ComponentKind, `gtm/pool/${string}`>, S extends Scope = Scope> =
  Part<Facts<K, S>, "bridge">;

/** A kind that a document can write. A document can only borrow an object of another kind. */
export type ComponentKind = keyof Components<Scope>;

interface Placed<S extends Scope> {
  /** The placement gives the authority of each role. */
  readonly role?: S["roles"];
  /** The full path of the object. */
  readonly name?: string;
  /** The dimensions over which the component repeats. */
  readonly for_each?: readonly S["dimensions"][];
}

/** A component that the document makes. */
interface Written<K, S extends Scope> extends Placed<S> {
  readonly management?: "managed";
  readonly spec?: Part<Facts<K, S>, "spec">;
  /** The components that each link uses. */
  readonly uses?: Part<Facts<K, S>, "uses">;
  /** The content of the object, by the digest of its bytes. */
  readonly document?: { readonly artifact: `sha256:${string}`; readonly format: Part<Facts<K, S>, "document"> };
  readonly bridges?: readonly Part<Facts<K, S>, "bridge">[];
}

/** An object that must exist, and that the document does not change. */
interface Borrowed<S extends Scope> extends Placed<S> {
  readonly management: Exclude<Management, "managed">;
  readonly spec?: never;
  readonly uses?: never;
  readonly document?: never;
  readonly bridges?: never;
}

/** A composite kind of a pack. Its `spec` has the parameters. */
interface Packed { readonly spec?: { readonly [parameter: string]: DocumentValue } }

/** A component whose kind the compiler does not know. The core checks it. */
interface Unchecked extends Placed<Scope> {
  readonly management?: Management;
  readonly spec?: { readonly [field: string]: DocumentValue };
  readonly uses?: { readonly [slot: string]: string | readonly string[] };
  readonly document?: { readonly artifact: string; readonly format: string };
  readonly bridges?: readonly {
    readonly to: string; readonly through: string; readonly name: string; readonly entry?: string;
    readonly management?: Management;
    readonly spec?: { readonly [field: string]: DocumentValue };
    readonly member?: { readonly [field: string]: DocumentValue };
  }[];
}

type Body<K extends string, S extends Scope, Pack extends string> =
  string extends K ? Unchecked
    : K extends ComponentKind ? Written<K, S> | Borrowed<S>
      : K extends KindName ? Borrowed<S>
        : K extends `${Pack}/${string}` ? Packed
          : { readonly kind: KindName };

/**
 * One component of a document. The names are those of the document, so the same object is valid YAML. With the kind, such
 * as `Component<"ltm/pool">`, it has the fields and the links of that kind.
 */
export type Component<K extends string = string, S extends Scope = Scope, Pack extends string = string> =
  { readonly kind: K } & Body<K, S, Pack>;

/** The values over which a component repeats: a list, or a label of the placement or of the inventory. */
export type Dimension =
  | { readonly values: readonly string[] }
  | { readonly from: "placement" | "inventory"; readonly label?: string };

/** The parts of a document that are not components. */
export interface DocumentHeader<Dimensions extends string = string, Pack extends string = string> {
  readonly version: 1;
  readonly application: string;
  readonly owner: string;
  /** The version of each pack that gives composite kinds. */
  readonly packs?: { readonly [Name in Pack]: number };
  readonly dimensions?: { readonly [Name in Dimensions]: Dimension };
}

declare const roles: unique symbol;

/**
 * A document. `Role` has the roles that a placement must bind, and `Parts` has the type of each component.
 */
export interface WorkloadDocument<
  Role extends string = string, Parts extends object = { readonly [name: string]: Component },
> extends DocumentHeader {
  readonly components: Parts;
  /** For the compiler only. No document has it. */
  readonly [roles]?: Role;
}

type ComponentsOf<S extends Scope, Pack extends string> = {
  readonly [Name in keyof S["kinds"]]: Component<S["kinds"][Name], S, Pack>;
};

/**
 * Gives a document its types. It returns its argument and does no I/O. The compiler then knows each field of each
 * component, each role, and the kind of the components that a link takes.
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
export function defineWorkload<
  const Kinds extends { readonly [name: string]: Word<KindName> },
  const Role extends string = never, const Dimensions extends string = never, const Pack extends string = never,
>(document: DocumentHeader<Dimensions, Pack> & {
  readonly components: {
    readonly [Name in keyof Kinds]: { readonly kind: Kinds[Name] } & Body<
      Kinds[Name], NoInfer<{ kinds: Kinds; dimensions: Dimensions; roles: Role }>, NoInfer<Pack>
    >;
  } & { readonly [name: string]: { readonly role?: Role; readonly [field: string]: unknown } };
}): WorkloadDocument<Role, ComponentsOf<{ kinds: Kinds; dimensions: Dimensions; roles: Role }, Pack>> {
  return document as never;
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

/** An AS3 declaration: JSON text, its parsed value, or the result of `parse` of `bigip-control/document/as3`. */
export type As3Declaration = string | Document | As3Json | AdcJson;

/** What `renderFast` sends: the name of a template, such as `examples/simple_tcp`, and its parameters. */
export interface FastRequest {
  name: string;
  /** A secret is a `SecretToken`. */
  parameters?: { readonly [name: string]: DocumentValue };
}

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

/** Starts the render of a template of FAST. */
export const fastRender = (device: DeviceHandle, request: FastRequest | string): Start<RawFastApplication> =>
  (sync, call) => native().deviceFastRender(sync, call, device, textOf(request));

/** The drafts of `device.workloads`, with the `Draft` of the entry. */
export abstract class WorkloadDrafts<D> {
  readonly #draft: DraftMaker<D>;
  readonly #device: DeviceHandle;
  readonly #finish: (raw: RawDraft) => D;

  /** @internal */
  protected constructor(token: typeof made, device: DeviceHandle, finish: (raw: RawDraft) => D) {
    onlyLibrary(token, "use device.workloads");
    this.#draft = draftsOn(device, finish);
    this.#device = device;
    this.#finish = finish;
  }

  /** Drafts a native document: an object from `defineWorkload`, or YAML or JSON text. No I/O. */
  native<Role extends string>(
    document: WorkloadDocument<Role, object> | string, options: RequestIdentity & { placement: Placement<NoInfer<Role>> },
  ): D {
    const { placement, requestId } = needed(options, "placement");
    return this.#draft("native", [textOf(document), JSON.stringify(placement), requestId]);
  }

  /**
   * Drafts an application of the Declarative API: JSON text, its parsed value, or the result of `parse` of
   * `bigip-control/document/declarativeApi`. No I/O.
   */
  declared(
    document: string | Document<Application> | Application | ApplicationJson, options: RequestIdentity & { owner: string },
  ): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("declared", [textOf(document), owner, requestId]);
  }

  /** Drafts the deletion of an application of the Declarative API, such as `/Common/shop`. It has no inverse. */
  retireDeclared(path: string, options: RequestIdentity & { owner: string }): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("retireDeclared", [path, owner, requestId]);
  }

  /**
   * Drafts the deployment of one tenant of an AS3 declaration. AS3 owns the full partition of the tenant, and deletes
   * each object that is there and not in the declaration. Call `compare` before the preview. No I/O.
   */
  as3(declaration: As3Declaration, options: RequestIdentity & { tenant: string; owner: string }): D {
    const { tenant, owner, requestId } = needed(options, "tenant", "owner");
    return this.#draft("as3", [textOf(declaration), tenant, owner, requestId]);
  }

  /** Drafts the removal of an AS3 tenant with each object in its partition. */
  retireAs3(tenant: string, options: RequestIdentity & { owner: string }): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#draft("retireAs3", [tenant, owner, requestId]);
  }

  /**
   * Drafts the deployment of an application from `renderFast`. AS3 deploys it with the other applications of the
   * tenant, as the device has them. Call `compare` before the preview. No I/O.
   */
  fast(application: FastApplication, options: RequestIdentity & { owner: string }): D {
    const { owner, requestId } = needed(options, "owner");
    return this.#finish(unwrap(
      native().deviceFastDraft(this.#device, fastHandle(application), String(owner), String(requestId))));
  }

  /**
   * Drafts the removal of one application of FAST. The others of the tenant stay. The last one goes with
   * `retireAs3`.
   */
  retireFast(change: RequestIdentity & { tenant: string; application: string; owner: string }): D {
    const { tenant, application, owner, requestId } = needed(change, "tenant", "application", "owner");
    return this.#draft("retireFast", [tenant, application, owner, requestId]);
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

/** The applications on a device, from `device.workloads`. Each method except `status` and `renderFast` gives a `Draft` and does no I/O. */
export class Workloads extends WorkloadDrafts<Draft> {
  readonly #device: DeviceHandle;

  static { workloadsOf = device => new Workloads(made, device); }

  private constructor(token: typeof made, device: DeviceHandle) {
    super(token, device, draftOf);
    this.#device = device;
    Object.freeze(this);
  }

  /**
   * Renders a template of FAST on the device. FAST makes no application, and gets a marker in place of each secret.
   */
  async renderFast(request: FastRequest | string, options?: WaitOptions): Promise<FastApplication> {
    return wait(options, fastRender(this.#device, request), fastOf);
  }

  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  async status<Role extends string>(
    document: WorkloadDocument<Role, object> | string, options: { placement: Placement<NoInfer<Role>> } & WaitOptions,
  ): Promise<readonly ObjectStatus[]> {
    return wait(options, statusRead(this.#device, document, options, "signal"), statusesOf, ["placement"]);
  }
}
