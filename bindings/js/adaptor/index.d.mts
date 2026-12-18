// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type {
  AppliedDeclaration, DeclaredApplicationRead, DeclaredApplications, DeclaredCheck, DeclaredPlan, Route, TmshOutput,
  TmshQuery, TmshWriter,
} from "../driver/index.mjs";
import type { Endpoint, Folder, JsonValue, ObjectPath } from "../model/index.mjs";
import type { AnyDriver, Driver, Read } from "../transport/index.mjs";
import type { SecretState, SecretToken } from "../secret/index.mjs";
import type { ConnectionSample, TimingSample } from "../profile/index.mjs";

/**
 * Kind of an object.
 * @deprecated A kind is text in catalogue form, such as `"ltm/pool"`. This name goes in the next minor version.
 */
export type ObjectKind = string;

/**
 * Key of an object: its authority, its kind in catalogue form, such as `"ltm/pool"`, and its name. It is the same
 * for REST and tmsh, which spell paths differently. The partition is the first folder of the name.
 */
export interface ObjectId {
  authority: string;
  kind: string;
  name: string;
}

/** Monitor policy. Test `mode` first, because only some modes have `minimum` and `monitors`. */
export type MonitorPolicy =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };

/** State of one object. `revision` identifies the observed version. */
export type Observation =
  | { state: "unknown" | "absent" }
  | { state: "versioned_absent"; revision: string }
  | { state: "present"; revision: string; value: JsonValue; restorable: boolean; owner?: string | null };

/** The driver cannot establish a field. `state` is the state of the observation. */
export class ProjectionError extends Error {
  constructor(id: ObjectId, property: string, state: Observation["state"]);
  readonly id: ObjectId;
  readonly property: string;
  readonly state: Observation["state"];
}

/** Observation and the writer that supplied it. An archive has no live writer, so `writer` is null. */
export interface Projection {
  writer: string | null;
  observation: Observation;
}

/** Link from one managed object to another. `property` names the field that holds the link. */
export class ObjectLink<T extends ManagedObject<any>> {
  constructor(parent: ManagedObject<any>, property: string, target: T);
  readonly parent: ManagedObject<any>;
  readonly property: string;
  readonly target: T;
}

/**
 * Object identity bound to one adaptor. Each access to a configured field, such as `Pool.members`, is a new read.
 *
 * `D` is the type of the driver. With a `CustomRestDriver`, each read gives a Promise. Thus use `await pool.members`.
 */
export class ManagedObject<D extends AnyDriver = Driver> {
  readonly id: ObjectId;
  readonly path: ObjectPath;
  readonly folder: Folder;
  readonly partition: string;
  observe(...fields: string[]): Read<D, Projection>;
}

/** LTM virtual server with links to its pool and iRules. */
export class VirtualServer<D extends AnyDriver = Driver> extends ManagedObject<D> {
  readonly destination: Read<D, Endpoint>;
  readonly pool: Read<D, Pool<D> | null>;
  readonly poolLink: Read<D, ObjectLink<Pool<D>> | null>;
  readonly rules: Read<D, Rule<D>[]>;
  /** Read the listener, optional pool and ordered iRules in one observation, so that they share a revision. */
  readConfiguration(): Read<D, VirtualReadback<D>>;
}

/** Listener and linked objects of a virtual server from one observation. */
export class VirtualReadback<D extends AnyDriver = Driver> {
  private constructor();
  readonly revision: string;
  readonly destination: Endpoint;
  readonly pool: Pool<D> | null;
  readonly rules: readonly Rule<D>[];
}

/** Configured pool member. `endpoint` is null when the address is unresolved. */
export class PoolMember<D extends AnyDriver = Driver> {
  readonly parent: Pool<D>;
  readonly property: "members";
  readonly name: string;
  readonly endpoint: Endpoint | null;
}

/** Monitor policy. `minimum` is null unless `mode` is `at_least`. */
export interface NativeMonitorPolicy {
  mode: "inherit" | "disabled" | "all_of" | "at_least";
  minimum: number | null;
  monitors: ObjectPath[];
}

/** Configured members and monitor policy from one observation. */
export class PoolReadback<D extends AnyDriver = Driver> {
  private constructor();
  readonly revision: string;
  readonly members: readonly PoolMember<D>[];
  readonly monitorPolicy: NativeMonitorPolicy;
}

/** LTM pool with named members and links to its monitors. */
export class Pool<D extends AnyDriver = Driver> extends ManagedObject<D> {
  /** Configured members. A REST read throws if the driver cannot make sure that the collection is complete. */
  readonly members: Read<D, PoolMember<D>[]>;
  /** Read members and monitor policy in one observation. If the pool changes during the read, this throws. */
  readConfiguration(): Read<D, PoolReadback<D>>;
  /** Endpoints parsed from the member names in the configuration. */
  readonly configuredEndpoints: Read<D, Endpoint[]>;
  readonly destinations: Read<D, Endpoint[]>;
  readonly monitorPolicy: Read<D, NativeMonitorPolicy>;
  readonly monitors: Read<D, Monitor<D>[]>;
}

/** LTM iRule. */
export class Rule<D extends AnyDriver = Driver> extends ManagedObject<D> {
  readonly source: Read<D, string>;
  /** Read event counters through direct REST. If the device changes during the read, this throws. */
  sampleTiming(): Read<D, TimingSample>;
}

/** Interval and timeout in seconds from one observation. */
export class MonitorTiming {
  private constructor();
  readonly revision: string;
  readonly interval: number;
  readonly timeout: number;
}

/** LTM TCP monitor. The interval and timeout are in seconds. */
export class Monitor<D extends AnyDriver = Driver> extends ManagedObject<D> {
  /** Monitor type that the driver reports. */
  readonly type: Read<D, string>;
  readonly interval: Read<D, number>;
  readonly timeout: Read<D, number>;
  /** Read the two durations in one observation. If one is not available or is not a safe integer, this throws. */
  readTiming(): Read<D, MonitorTiming>;
}

/** BIG-IP DNS pool. Each member name includes its server. */
export class DnsPool<D extends AnyDriver = Driver> extends ManagedObject<D> {
  readonly recordType: Read<D, string>;
  readonly memberNames: Read<D, string[]>;
}

/** BIG-IP DNS wide IP with links to its pools. */
export class WideIp<D extends AnyDriver = Driver> extends ManagedObject<D> {
  readonly recordType: Read<D, string>;
  readonly pools: Read<D, DnsPool<D>[]>;
}

/**
 * Managed reads of one authority through one driver, the write of a secret, and tmsh. `D` is the type of the driver.
 * With a `CustomRestDriver`, each read gives a Promise.
 */
export class Adaptor<D extends AnyDriver = Driver> {
  readonly authority: string;
  readonly driver: D;
  /** Object from its kind in catalogue form, such as `"ltm/pool"`, and its full path. */
  reference(kind: string, path: string | ObjectPath): ManagedObject<D>;
  virtualServer(path: string | ObjectPath): VirtualServer<D>;
  pool(path: string | ObjectPath): Pool<D>;
  rule(path: string | ObjectPath): Rule<D>;
  monitor(path: string | ObjectPath): Monitor<D>;
  dnsPool(path: string | ObjectPath): DnsPool<D>;
  wideIp(path: string | ObjectPath): WideIp<D>;
  resolve(id: ObjectId): ManagedObject<D>;
  observe(id: ObjectId, fields: string[]): Read<D, Projection>;
  /**
   * Write a secret to one field of an object that exists. Only the driver gets the value, from its `secrets`. This
   * then reads the field again, and makes sure that the device encrypted the value. It does not save the
   * configuration.
   * @param component Component, such as `ltm monitor http`.
   * @param object Object, such as `/Common/probe`.
   * @param field Field, such as `password`.
   * @throws `SecretError` if the value is not available or is not on the device.
   * @throws `TypeError` if the driver reads an archive.
   * @throws `BindingError` if the connection fails, or the field is not for a secret.
   * @throws `Error` if the bridge process stops before it answers. The device possibly has the value.
   */
  writeSecret(component: string, object: string | ObjectPath, field: string, token: SecretToken): Promise<SecretState>;
  /**
   * Read any component of tmsh: its configuration, its state or its manual page. The driver can use SSH, iControl REST
   * or a function of the user.
   *
   * @throws `TypeError` if the driver reads an archive, or a field of the query is not correct.
   * @throws `BindingError` if the query is not valid, or tmsh refuses it.
   */
  tmsh(query: TmshQuery): Read<D, TmshOutput>;
  /**
   * Make a writer that changes the device through tmsh. This opens no connection.
   *
   * @param options `limitSeconds` is the longest time for one change, and is 30 by default. Over iControl REST, a
   * request also has the limit of its connection.
   * @throws `TypeError` if the driver reads an archive.
   */
  tmshWriter(options?: { limitSeconds?: number }): TmshWriter;
  /** Read the two legs of each connection to a listener port, from 0 to 65535, through direct REST. */
  sampleConnections(listenerPort: number): Read<D, ConnectionSample>;
  /** Read the path of each application of the Declarative API, through direct REST. */
  declaredApplications(): Read<D, DeclaredApplications>;
  /** Read an application, such as `/Common/shop`, as it is now. */
  declaredApplication(application: string | ObjectPath): Read<D, DeclaredApplicationRead>;
  /** Find what prevents a plan on this device. This changes nothing. */
  checkDeclared(plan: DeclaredPlan): Read<D, DeclaredCheck>;
  /**
   * Check a plan, send its request, and compare the result with the declaration. This needs a `RestDriver`, and
   * does not accept a `CustomRestDriver`.
   *
   * Set `onlyWriter` to true only if nothing else changes the application or its objects until this
   * method returns. No device is qualified for a write yet. Thus a plan that needs a request always
   * causes a `BindingError` with the code `deployment_blocked`, and sends nothing.
   */
  applyDeclared(plan: DeclaredPlan, options?: { readonly onlyWriter?: boolean }): AppliedDeclaration;
  route(template: string, ...parameters: string[]): Route<D>;
}
