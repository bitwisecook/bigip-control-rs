// SPDX-License-Identifier: MIT

/// <reference lib="esnext.disposable" />

import type {
  Authority, CustomRestDriver, Ingress, Instruction, JsonValue, Manifest, ObjectId, ObjectKind, Observation, PlanStep, PreviewStep, Release, Rollout,
} from "./index.mjs";

/** The driver cannot establish a field. `state` is the state of the observation. */
export class ProjectionError extends Error {
  constructor(id: ObjectId, property: string, state: Observation["state"]);
  readonly id: ObjectId;
  readonly property: string;
  readonly state: Observation["state"];
}

/** Absolute folder path. `segments` does not include the partition, and `parent` is null at the partition root. */
export class Folder {
  constructor(path: string);
  readonly path: string;
  readonly partition: string;
  readonly segments: readonly string[];
  readonly parent: Folder | null;
  toString(): string;
}

/** Qualified object path. `resolve` starts a relative reference at the folder of this object. */
export class ObjectPath {
  constructor(path: string);
  readonly path: string;
  readonly name: string;
  readonly folder: Folder;
  readonly partition: string;
  resolve(reference: string | ObjectPath): ObjectPath;
  toString(): string;
}

/** Parsed BIG-IP endpoint. A part that the source does not have is null, and an explicit zero stays zero. */
export class Endpoint {
  private constructor();
  readonly source: string;
  readonly address: string;
  readonly family: 4 | 6 | null;
  readonly folder: Folder | null;
  readonly partition: string | null;
  readonly routeDomain: number | null;
  readonly port: number | null;
  readonly portSpelling: string | null;
  readonly ip: string | null;
  readonly hostname: string | null;
  toString(): string;
  toJSON(): string;
}

/** Archive formats. */
export type ArchiveFormat = "scf" | "ucs" | "qkview";

/** Read-only driver for a saved configuration. The default format is `scf`, and the passphrase decrypts a UCS. */
export class ArchiveDriver {
  #private;
  constructor(path: string, options?: { format?: ArchiveFormat; passphrase?: string });
}

/** Connection settings. The defaults are port 443, TLS verification and a timeout of 30 seconds. */
export interface RestOptions {
  host: string;
  username: string;
  password: string;
  port?: number;
  verifyTLS?: boolean;
  timeoutSeconds?: number;
  /** Gets the value of a token for `Adaptor.writeSecret`. */
  secrets?: SecretSource | null;
}

/** iControl REST driver. */
export class RestDriver {
  #private;
  constructor(options: RestOptions);
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
}

/** tmsh driver over SSH or over the iControl REST utility. Only SSH can write a secret. */
export class TmshDriver {
  #private;
  private constructor();
  static overSSH(
    options: Pick<RestOptions, "host" | "username" | "password" | "port" | "secrets"> & { knownHosts: string },
  ): TmshDriver;
  /** Run tmsh over HTTPS. */
  static overREST(driver: RestDriver): TmshDriver;
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
}

/** Drivers of the library. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

/** Drivers that an adaptor can use. */
export type AnyDriver = Driver | CustomRestDriver;

/** Result of a read. A `CustomRestDriver` gives a Promise, and a driver of the library gives the value. */
export type Read<D extends AnyDriver, T> = D extends CustomRestDriver ? Promise<T> : T;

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
 * Part of a tmsh request after the component and the name. A string is one name, option or value, and the library adds
 * the necessary quotes. An array is a list or a group of settings, which tmsh has in braces. A `SecretToken` is the
 * place for a secret, after an option such as `password`. Only SSH permits it.
 */
export type TmshArgument = string | SecretToken | readonly TmshArgument[];

/** Read of one component. Without a name and a pattern, it reads the objects in all folders. */
export interface TmshQuery {
  /**
   * `list`, which is the default, reads configuration, and all properties if there are no arguments. `show` reads the
   * state or the statistics, with exact numbers. `help` reads the manual page.
   */
  action?: "list" | "show" | "help";
  /** Component, such as `ltm pool`, a module such as `ltm`, or `/` for all modules. */
  component: string;
  /** One object. The library refuses a pattern here. */
  name?: string | ObjectPath;
  /** Objects with a name that agrees, such as `/Common/web*`. */
  pattern?: string;
  /** Objects in one folder and in the folders below it. */
  folder?: string | Folder;
  /** For example the names of properties. */
  arguments?: readonly TmshArgument[];
  /** Leaves out each setting with its default value, as a saved configuration does. */
  withoutDefaults?: boolean;
}

/** Verb of a command. The device decides if a component accepts it. */
export type TmshVerb =
  | "cp" | "create" | "delete" | "generate" | "install" | "load" | "modify" | "mv" | "publish" | "reset-stats"
  | "restart" | "revoke" | "run" | "save" | "send-mail" | "start" | "stop" | "uninstall";

/** Command that can change a device. */
export type TmshCommand =
  | {
    verb: TmshVerb;
    /** Component, such as `ltm pool`. */
    component: string;
    /** One object. The library refuses a name that can select more than one. */
    name?: string | ObjectPath;
    /** Each object of one folder with a name that agrees, such as `/Common/web*`. */
    pattern?: string;
    /** What follows the name. */
    arguments?: readonly TmshArgument[];
  }
  | {
    verb: "reboot" | "shutdown";
    /** For example a slot or a boot volume. */
    arguments?: readonly TmshArgument[];
  }
  | {
    verb: "save-to-file";
    /** `show` query. Its output goes to a new file in `/shared` on the device. */
    query: TmshQuery;
    /** Name of the file, without a folder. */
    file: string;
  };

/** `validate` finds the errors and changes nothing. `apply` makes all the changes or none. */
export type TmshMode = "validate" | "apply";

/** One object in an output. */
export interface TmshEntry {
  /** Text before the brace, such as `ltm pool web`. */
  readonly header: string;
  /** Name with its folder, if the object has one. */
  readonly name: string | null;
  /** Text in the braces. For an iRule, this is its source. */
  readonly body: string;
  /**
   * Names and values in their order, as tmsh writes them. A value that is a list or a group has its braces. The source
   * of an iRule has no settings.
   */
  readonly settings: ReadonlyArray<readonly [name: string, value: string]>;
}

/** Output of a query. */
export interface TmshOutput {
  /** Text as tmsh wrote it, without the warnings. */
  readonly text: string;
  /** Warnings, for example that a component is deprecated. */
  readonly warnings: readonly string[];
  /** Options that the library added and the component accepted. Without `raw`, tmsh can round a number. */
  readonly options: readonly string[];
  /** Objects, or null if the text is a table or other text. */
  readonly entries: readonly TmshEntry[] | null;
}

/**
 * How far a change came. `NotSent`: the device did not get it. `MaybeDelivered`: the result is not known, so read the
 * objects before you send another change. `Answered`: the device refused it.
 */
export type TmshDelivery = "NotSent" | "MaybeDelivered" | "Answered";

/** The device did not confirm a change. The message has no value of a secret. `cause` has the error below this one. */
export class TmshError extends Error {
  constructor(delivery: TmshDelivery, message: string, options?: ErrorOptions);
  readonly delivery: TmshDelivery;
}

/**
 * Changes a device through tmsh. Each method sends its change one time. It does not read the objects before or after,
 * and it does not save the configuration. To save it, run `{ verb: "save", component: "sys config" }`.
 *
 * Each method rejects with a `TmshError` if the change is not valid or the device did not confirm it, and with a
 * `SecretError` if a secret is not available. Then the device did not get the change.
 *
 * @example
 * ```ts
 * const writer = adaptor.tmshWriter();
 * const change: TmshCommand = { verb: "modify", component: "ltm pool", name: "/Common/web",
 *   arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]] };
 * await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
 * await writer.run(change);
 * ```
 */
export class TmshWriter {
  #private;
  private constructor();
  /** Run one command, and give the text that tmsh wrote. */
  run(command: TmshCommand): Promise<string>;
  /** Run commands in one transaction. Each one must create, modify or delete one object. */
  transaction(commands: readonly TmshCommand[], mode: TmshMode): Promise<void>;
  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   */
  merge(configuration: string, mode: TmshMode): Promise<void>;
  /**
   * Change the text of one object, as the `edit` command of tmsh does. If the text is the same, this gives false, and
   * the device gets no change. A merge does not remove a member of a list. Another user can change the object between
   * the read and the merge.
   *
   * @param edit Gets the text without the default values, and gives the new text.
   */
  edit(
    component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string | Promise<string>,
  ): Promise<boolean>;
}

/**
 * Managed reads of one authority through one driver, the write of a secret, and tmsh. `D` is the type of the driver.
 * With a `CustomRestDriver`, each read gives a Promise.
 */
export class Adaptor<D extends AnyDriver = Driver> {
  readonly authority: string;
  readonly driver: D;
  reference(kind: ObjectKind, path: string | ObjectPath): ManagedObject<D>;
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

/** Query arguments. Each name can occur only once. */
export type Query = URLSearchParams | Record<string, string | number | boolean>;

/** Read-only catalogue route with its path parameters. */
export class Route<D extends AnyDriver = Driver> {
  readonly template: string;
  readonly parameters: readonly string[];
  /** Read the collection or resource. */
  get(query?: Query): Read<D, RestResponse>;
  /** Read the response headers. */
  head(query?: Query): Read<D, RestResponse>;
  /** Read the methods that the device advertises for this route. */
  options(query?: Query): Read<D, RestResponse>;
  /** Encode the request target without a connection to the device. */
  requestTarget(query?: Query): string;
}

/** HTTP response. `headerEntries` keeps repeated headers. */
export class RestResponse {
  readonly status: number;
  readonly headerEntries: ReadonlyArray<readonly [string, string]>;
  readonly headers: Headers;
  /** Body bytes from the REST driver. */
  readonly body: Uint8Array;
  text(): string;
  json(): JsonValue;
}

/** Desired topology. Its endpoint fields can contain `Endpoint` objects. */
export interface DesiredManifest {
  application: string;
  revision: string;
  authorities: Record<string, Authority>;
  sites: Array<{ name: string; listener: ObjectId; dnsMember: ObjectId }>;
  publication: ObjectId;
  objects: Array<{
    id: ObjectId;
    desired: Record<string, JsonValue | Endpoint | SecretToken | Array<Endpoint | {name: string; address: Endpoint}>>;
    requires?: ObjectId[]; borrowed?: boolean;
  }>;
}

/**
 * Why a secret is not available, or why it is not on the device.
 *
 * - `no_resolver`: the driver has no resolver, or the agent has none for the kind of the source.
 * - `not_found`: the resolver does not have the secret.
 * - `resolver_failed`: the resolver failed.
 * - `invalid_value`: the value is empty, is not text or starts with `$M$`.
 * - `unknown_secret`, `unknown_source`: the map has no secret or no source with this name.
 * - `not_allowed`: the map does not permit this application to use this location.
 * - `invalid_location`: the location has an empty, `.` or `..` part.
 * - `invalid_token`: the token has text that is not permitted.
 * - `not_written`: the driver did not send the change, for example because the object does not exist.
 * - `refused`: the device refused the change.
 * - `uncertain`: the device possibly has the value. Read the object before you write again.
 * - `unconfirmed`: the device accepted the value, but the read after the write failed.
 * - `not_encrypted`: the device shows the value as clear text. Replace the secret at its source.
 */
export type SecretReason =
  | "no_resolver" | "not_found" | "resolver_failed" | "invalid_value"
  | "unknown_secret" | "unknown_source" | "not_allowed" | "invalid_location" | "invalid_token"
  | "not_written" | "refused" | "uncertain" | "unconfirmed" | "not_encrypted";

/**
 * How the device shows a field after the write. `not_shown` means that the device accepted the change, but does not
 * show the field. REST also ignores a field that the object does not have, so examine the name of the field.
 */
export type SecretState = "encrypted" | "not_shown";

/**
 * A secret is not available, or is not on the device. The message never has the value.
 *
 * If a resolver failed, `cause` has its error. That error can repeat a part of the answer from the store, and
 * `console.error` prints it. Thus write only `reason` and `message` to a log.
 */
export class SecretError extends Error {
  constructor(reason: SecretReason, message: string, options?: ErrorOptions);
  readonly reason: SecretReason;
}

/** Says which secret a field uses. Use it in a manifest or a declaration in place of the value. */
export class SecretToken {
  /**
   * @param secret Name of the secret. If there is a source, it is a location in that source, such as
   * `kv/shop/probe#password`, or the ARN of a secret in AWS.
   * @param options Source with the location, and the version. Without a version, the source selects it.
   */
  constructor(secret: string, options?: { source?: string | null; version?: string | null });
  readonly secret: string;
  readonly source: string | null;
  readonly version: string | null;
  /** The token as text for a person. */
  toString(): string;
  /** The form in a plan. */
  toJSON(): { secret: string; source?: string; version?: string };
}

/**
 * What a resolver needs to get one secret. Without a secret map, `location` is the text of the token, and `kind`,
 * `settings` and `application` are empty.
 */
export interface SecretLookup {
  /** Where the secret is, such as its path in a store or its name. */
  readonly location: string;
  /** Name of the source in the token or in the map, or empty text. */
  readonly source: string;
  /** Version to get, or null if the store selects it. */
  readonly version: string | null;
  /** Kind of the source in the map, such as `vault`. */
  readonly kind: string;
  /** Other fields of the source, such as its address and role. */
  readonly settings: Readonly<Record<string, string>>;
  /** Application that uses the secret. */
  readonly application: string;
}

/** Fields of a secret map. The other fields of a source are its settings. */
export interface SecretMapFields {
  sources?: Record<string, {
    kind: string;
    allow?: Array<{ application: string; locations: string[] }>;
    [setting: string]: string | number | boolean | Array<{ application: string; locations: string[] }> | undefined;
  }>;
  secrets?: Record<string, { source: string; secret: string; version?: string }>;
}

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on the agent. It
 * has no secret value. Make one with `ManagementClient.secretMap`.
 */
export class SecretMap {
  private constructor();
  /** Kind of each source, by the name of the source. */
  readonly sources: ReadonlyMap<string, string>;
  /** Names that a token can use without a source. */
  readonly names: readonly string[];
  /**
   * Find the source and the location of a token. This does not connect to the source.
   * @throws `SecretError` if the map does not permit the lookup.
   */
  lookup(application: string, token: SecretToken): SecretLookup;
  /** The fields of the map. */
  toJSON(): SecretMapFields;
}

/**
 * Value of one secret. `JSON.stringify` refuses it, and no text form shows it. JavaScript cannot overwrite a string,
 * so each copy that is text stays in memory until the garbage collector removes it.
 */
export class SecretValue implements Disposable {
  /** The value uses an array without a copy. */
  constructor(secret: string | Uint8Array);
  /** The secret as text. */
  reveal(): string;
  /** The bytes of the secret. `clear` overwrites this array. */
  revealBytes(): Uint8Array;
  /** Overwrite the bytes of the secret. A `using` statement does this at the end of its block. */
  clear(): void;
  [Symbol.dispose](): void;
  /** Throws a TypeError, because a secret must not be saved. */
  toJSON(): never;
}

/**
 * What a resolver returns. Null and undefined mean that it does not have the secret. The library overwrites a
 * `Uint8Array` or a `SecretValue` after its use, so return a new one for each call.
 */
export type FoundSecret = string | Uint8Array | SecretValue | null | undefined;

/** Gets secrets from one place, such as a store or a file. For your store, write a class with this method. */
export interface SecretResolver {
  /**
   * Get one secret. An error means that the resolver cannot answer. The driver calls this one time for each token
   * in a change. Use a time limit for each request to a store.
   */
  resolve(lookup: SecretLookup): FoundSecret | Promise<FoundSecret>;
}

/** Function that does the same as `SecretResolver.resolve`. */
export type SecretResolverFunction = (lookup: SecretLookup) => FoundSecret | Promise<FoundSecret>;

/** Resolver, or a function that does the same. */
export type SecretSource = SecretResolver | SecretResolverFunction;

/**
 * Get the value of a token as `Adaptor.writeSecret` does. Use this to test a resolver, or if your program sends a
 * secret itself. Call `clear` after you use the value.
 * @throws `SecretError` if the resolver does not give a value that is permitted.
 */
export function resolveSecret(resolver: SecretSource | null, token: SecretToken): Promise<SecretValue>;

/**
 * Ask other resolvers in order, and return the first value. This asks the next resolver only if one does not have
 * the secret. A resolver that fails stops the search, because the next one can have an old value.
 */
export class ChainSecretResolver implements SecretResolver {
  constructor(...resolvers: SecretSource[]);
  resolve(lookup: SecretLookup): Promise<FoundSecret>;
}

/**
 * Secret map with a resolver for each kind of source. Use it in an agent that serves more than one application.
 *
 * @example
 * ```ts
 * const agent = new SecretAgent(client.secretMap(readFileSync("agent.toml", "utf8")), {
 *   vault: ({ settings, location }) => readVault(settings.address, location),
 * });
 * await agent.check("checkout", new SecretToken("checkout-probe")); // before the first write
 * const driver = new RestDriver({ host, username, password, secrets: agent.forApplication("checkout") });
 * ```
 */
export class SecretAgent {
  /** `resolvers` has the resolver for each kind of source, such as `vault`. */
  constructor(map: SecretMap, resolvers: Record<string, SecretSource>);
  readonly map: SecretMap;
  /**
   * Resolver for the driver that writes for one application. If the source does not have the secret, it gives null,
   * so that a `ChainSecretResolver` asks the next resolver. Each other failure stops the chain.
   */
  forApplication(application: string): SecretResolverFunction;
  /**
   * Make sure that the agent can supply a secret now. This gets the value and discards it, because only a read
   * shows that the source gives the secret.
   * @throws `SecretError` if the agent cannot supply the secret.
   */
  check(application: string, token: SecretToken): Promise<void>;
  /**
   * Get the value of a secret. A driver that has a resolver from `forApplication` calls this itself. Call `clear`
   * after you use the value.
   * @throws `SecretError` if the agent cannot supply the secret.
   */
  get(application: string, token: SecretToken): Promise<SecretValue>;
}

/** One connected driver for each authority, or an isolated fixture with optional faults. */
export type EstateTarget = { drivers: Record<string, Driver> } | {
  observed?: Array<{ id: ObjectId; observation: Observation }>;
  reject?: ObjectId;
  failVerification?: ObjectId;
  rollbackAfterApply?: boolean;
  blockDrain?: boolean;
  /**
   * Secret map of the agent for each authority. The checks then refuse a secret that its agent does not supply.
   * Without this, they accept each secret.
   */
  agents?: Record<string, SecretMap>;
};

/** Identity of a planned object. `path` is null when the authority gives an unqualified name. */
export class EstateObjectId implements ObjectId {
  constructor(id: ObjectId);
  readonly authority: string;
  readonly partition: string;
  readonly kind: ObjectKind;
  readonly name: string;
  readonly path: ObjectPath | null;
}

/** One planned change and the objects that must be ready first. `activation` is true if the step activates traffic. */
export interface EstatePlanStep extends PlanStep {
  id: EstateObjectId;
  requires: EstateObjectId[];
}

/** Plan step after comparison with the observations. `reason` explains a blocked action. */
export interface EstatePreviewStep extends EstatePlanStep {
  action: PreviewStep["action"];
  reason: PreviewStep["reason"];
}

/** Failed read of one object in a connected preview. */
export interface ReadDiagnostic {
  id: EstateObjectId;
  message: string;
  classification: string | null;
  delivery: string | null;
}

/** Result of a fixture deployment. `pending` lists the objects that still have a compensation to do. */
export interface DeploymentOutcome {
  mode: "apply" | "rollback" | "complete" | "rolled_back";
  failure: string | null;
  pending: EstateObjectId[];
  writes: Array<{ object: EstateObjectId; restoring: boolean; applied: boolean }>;
  observed: Array<{ id: EstateObjectId; observation: Observation }>;
}

/** Manifest bound to connected drivers or to an isolated fixture. An estate does not write to a device. */
export class Estate {
  /**
   * Find the secrets that the agent of each authority must supply. This opens no connection. Before a deployment,
   * use `SecretAgent.check` for each of them.
   */
  secrets(): Map<string, SecretToken[]>;
  preview(): { steps: EstatePreviewStep[]; diagnostics: ReadDiagnostic[] };
  check(): { ready: boolean; blockers: Array<{ id: EstateObjectId | null; reason: string }> };
  deploy(): DeploymentOutcome;
  rehearse(): DeploymentOutcome;
}

/** Blue/green or canary release of a typed topology. */
export interface NativeRelease {
  topology: DesiredManifest;
  blueRevision: string;
  greenRevision: string;
  ingress: Record<string, Ingress>;
  rollout: Rollout;
}

/** Target and its part of the traffic. 10,000 basis points equals 100 percent. */
export interface TrafficWeight {
  target: EstateObjectId;
  basisPoints: number;
}

/** One rollout stage. `allocations` uses the site name as its key. */
export interface ReleaseStage {
  number: number;
  promotion: boolean;
  estateRevision: string;
  steps: EstatePlanStep[];
  allocations: Map<string, { ingress: EstateObjectId; before: TrafficWeight[]; after: TrafficWeight[] }>;
}

/** Ordered stages of a rollout. */
export interface ReleasePlan {
  application: string;
  blueRevision: string;
  greenRevision: string;
  stages: ReleaseStage[];
}

/** Counters and CPU cycles for one event and priority. A null counter was not in the response. */
export interface EventTiming {
  event: string;
  priority: bigint | null;
  executions: bigint | null;
  failures: bigint | null;
  aborts: bigint | null;
  minCycles: bigint | null;
  avgCycles: bigint | null;
  maxCycles: bigint | null;
}

/** Counters from a rule stats response. */
export interface RuleTiming {
  path: string;
  generation: bigint | null;
  events: EventTiming[];
  warning: string | null;
}

/** Identity of the local device, which is the same before and after the read. */
export interface DeviceIdentity {
  member: string;
  version: string;
  build: string;
}

/** Device identity and event counters from one read. */
export interface TimingSample {
  device: DeviceIdentity;
  timing: RuleTiming;
}

/** IP address with an optional route domain and port. */
export interface ConnectionEndpoint {
  readonly ip: string;
  readonly routeDomain: number | null;
  readonly port: number | null;
}

/** Counters for one leg. The device is the receiver of `bytesReceived` and the sender of `bytesSent`. */
export interface LegCounters {
  readonly bytesReceived: bigint | null;
  readonly bytesSent: bigint | null;
  readonly packetsReceived: bigint | null;
  readonly packetsSent: bigint | null;
}

/** One connection with its client leg and origin leg. `appliance` is the source address of the device. */
export interface Connection {
  readonly client: ConnectionEndpoint;
  readonly listener: ConnectionEndpoint;
  readonly appliance: ConnectionEndpoint | null;
  readonly origin: ConnectionEndpoint | null;
  readonly clientLeg: LegCounters;
  readonly originLeg: LegCounters;
  readonly ipProtocol: number | null;
  readonly idleSeconds: bigint | null;
  readonly slot: string | null;
  readonly tmm: bigint | null;
}

/** Connections to a listener port. */
export interface ConnectionTable {
  readonly listenerPort: number;
  readonly connections: readonly Connection[];
  readonly warning: string | null;
}

/** Connection table and device identity from one read. */
export interface ConnectionSample {
  readonly device: Readonly<DeviceIdentity>;
  readonly table: ConnectionTable;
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
  /** `settings` has the other fields that the Declarative API accepts for an application. */
  constructor(application: string | ObjectPath, resources: readonly DeclaredResource[], settings?: Record<string, JsonValue>);
  readonly application: ObjectPath;
  readonly resources: readonly DeclaredResource[];
  readonly settings: Readonly<Record<string, JsonValue>>;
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
 * Difference between two declarations of one application. It does not prove that a device will accept the desired
 * declaration. For the plan that goes back, exchange the two declarations.
 */
export interface DeclaredPlan {
  readonly application: ObjectPath;
  readonly action: DeclaredAction;
  /** The desired objects in their order, and then the objects to remove. */
  readonly changes: readonly DeclaredChange[];
  readonly previous: Declaration | null;
  readonly desired: Declaration | null;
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
  readonly delivery: "NotSent" | "MaybeDelivered" | "Answered";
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

/** Captured profiler records, and the virtual server, iRule and event to select from them. */
export interface Capture {
  virtualPath: string;
  rule: string;
  event: string;
  records: string;
  newestFirst?: boolean;
}

/** Replay report. Counters and raw times are bigint, so that no digits are lost. */
export interface ReplayReport {
  frames: Array<{
    frame: string; subject: string; parent: number | null; firstLine: number; lastLine: number | null;
    flow: string; tmm: string; firstRawTime: bigint; lastRawTime: bigint | null;
  }>;
  instructions: Array<{ opcode: string; parent: number; line: number }>;
  commandStacks: Array<{ stack: string[]; count: bigint }>;
  opcodeStacks: Array<{ stack: string[]; count: bigint }>;
  malformedLines: number[];
  incompleteEvents: number;
  unattributedRecords: number;
  captureNotices: number[];
}

/** Captured bytecode and its command map as byte arrays. */
export interface Bytecode {
  code: Uint8Array;
  source: Uint8Array;
  commandCount: number;
  commandMap: Uint8Array;
  commandMapOffsets: [number, number, number, number];
  literals?: Uint8Array[];
}

/** Decoded instruction. The branch targets, source range and execution count can be null. */
export interface NativeInstruction {
  pc: number;
  opcode: number;
  mnemonic: string;
  operandHex: string;
  operands: Array<{ kind: Instruction["operands"][number]["kind"]; value: number }>;
  literalIndex: number | null;
  targetPC: number | null;
  fallthroughPC: number | null;
  executions: bigint | null;
  source: { startByte: number; endByte: number; startLine: number; endLine: number } | null;
}

/** Decoded bytecode with lookup by address and by branch target. */
export class DecodedBytecode {
  readonly build: string;
  readonly source: string;
  readonly sourceDigest: string;
  readonly literalHex: string[] | null;
  readonly instructions: NativeInstruction[];
  readonly controlFlow: {
    blocks: Array<{ startPC: number; endPC: number }>;
    edges: Array<{ fromPC: number; toPC: number; kind: string; lane: number }>;
  };
  instructionAt(pc: number): NativeInstruction | null;
  target(instruction: NativeInstruction): NativeInstruction | null;
}

/** Client that sends each operation to the shared Rust library. `request` must be synchronous. */
export class ManagementClient {
  /** Encode a v21 route template, path parameters and query as a request target. This opens no connection. */
  restRequestTarget(template: string, parameters?: readonly string[], query?: Query): string;
  constructor(request: (operation: string, input: unknown) => unknown);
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
