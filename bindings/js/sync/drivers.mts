// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The connection and the drivers of the sync entry. Their raw operations wait, and take only sync functions.

import { block, blockSteps } from "../adaptor/call.mjs";
import { blockDriver, blockRrdHistory, overInventory, overInventorySet, SETTINGS } from "../adaptor/drivers.mjs";
import type { Credential, DriverSettings } from "../adaptor/drivers.mjs";
import type { DriverTree } from "../driver/composition.mjs";
import type { FixtureAnswer } from "../adaptor/fixture.mjs";
import type { SyncOptions } from "../adaptor/run.mjs";
import { inventoryCaptures, inventoryDocument, inventoryOf, inventorySelection, inventorySnapshotOf, syncInventorySetOf } from "../driver/inventory.mjs";
import type { InventoryRequest, InventorySet, InventorySnapshot, RestInventory } from "../driver/inventory.mjs";
import type { RrdQuery, RrdSample } from "../driver/rrd.mjs";
import { applicationsOf, checkOf, declaredPath, readOf } from "../driver/declared.mjs";
import type {
  DeclaredApplicationRead, DeclaredApplications, DeclaredCheck, DeclaredPlan,
} from "../driver/declared.mjs";
import { RouteFacts, inspection, responseOf } from "../driver/rest.mjs";
import type { Method, Query, RestResponse } from "../driver/rest.mjs";
import { WriterSteps, tmshQuery } from "../driver/tmsh.mjs";
import type { TmshCommand, TmshMode, TmshOutput, TmshQuery, WriterOptions } from "../driver/tmsh.mjs";
import { tlsListenerRequest } from "../driver/tls-listener-receipt.mjs";
import type { TLSListenerReceipt, TLSListenerReview } from "../driver/tls-listener-receipt.mjs";
import { captureTCPReceipt, checkedTCPReview } from "../driver/tcp-receipt.mjs";
import type { TCPConnectionReceipt, TCPConnectionReview } from "../driver/tcp-receipt.mjs";
import type { RawTCPSample } from "../driver/tcp.mjs";
import { tcpListenerScope, tcpOwnerScope, tcpRequest, tcpSampleOf } from "../driver/tcp.mjs";
import type { TCPListenerScope, TCPOwnerScope, TCPSample, TCPTuple } from "../driver/tcp.mjs";
import { frozen, made, onlyLibrary } from "../internal.mjs";
import type { ObjectPath } from "../model/index.mjs";
import { connectionLookupOf, connectionSampleOf, lookupInput, timingSampleOf } from "../profile/profile.mjs";
import type { ConnectionLookup, ConnectionLookupSample, ConnectionSample, DeviceIdentity, TimingSample } from "../profile/profile.mjs";
import type { FoundSecret, SecretLookup } from "../secret/index.mjs";
import { Connection as AnyConnection } from "../transport/connection.mjs";
import type { RestAnswer, RestRequest } from "../transport/exchange.mjs";
import { ConnectedDriver } from "../transport/options.mjs";
import type { TmctlDriver } from "../transport/options.mjs";
import { portOf, restOptions, tmshOptions } from "../transport/transport.mjs";
import type { ArchiveDriver, RestOptions, TmshOptions } from "../transport/transport.mjs";

/** What an exchange of the sync entry gives: never a Promise. A `Response` of `fetch` needs the main entry. */
export type SyncExchangeAnswer = RestAnswer | FixtureAnswer;

/** An exchange of the sync entry. `send` returns its answer, and is not `async`. */
export interface SyncExchangeLike {
  send(request: RestRequest): SyncExchangeAnswer;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/** A resolver of the sync entry. It returns its answer, and is not `async`. */
export type SyncResolver =
  | { resolve(lookup: SecretLookup): FoundSecret }
  | ((lookup: SecretLookup) => FoundSecret);

/** A credentials function of the sync entry. It returns the password, or null, and is not `async`. */
export type SyncCredentialsFunction = (authority: string, account: string) => Credential;

/** The transport to one authority. It holds no password: at each login the driver asks `credentials`. */
export class Connection extends AnyConnection {
  /** iControl REST through your sync exchange: an `Exchange`, an object with `send(request)`, or a function. */
  static override exchange(
    exchange: SyncExchangeLike | ((request: RestRequest) => SyncExchangeAnswer),
  ): Connection {
    return super.exchange(exchange);
  }
}

/** The sync functions of the program that a driver asks for a password and for a secret. */
export interface SyncDriverSettings {
  /** Gives the password of an account. The driver calls it at each login. Null fails the login. */
  credentials?: SyncCredentialsFunction | null | undefined;
  /** Gives the value of each `SecretToken`. The driver calls it just before the send. */
  secrets?: SyncResolver | null | undefined;
}

/** Options of a raw operation of a driver: the functions that it asks for a password or a secret, and the wait. */
export interface SyncDriverOptions extends SyncDriverSettings, SyncOptions {}

const raw = <T, R>(
  driver: ConnectedDriver, operation: string, input: unknown, options: SyncDriverOptions | undefined,
  finish: (value: T) => R,
): R => blockDriver(driver, operation, input, options, finish);

let routeOf: (driver: ConnectedDriver, template: string, parameters: readonly string[]) => Route;

/**
 * Read-only catalogue route with its path parameters, on the connection of a driver. `RestDriver.route` makes it. The
 * options of each read have `credentials`, a function that gives the password of the account.
 */
export class Route extends RouteFacts {
  readonly #driver: ConnectedDriver;

  static { routeOf = (...parts) => new Route(made, ...parts); }

  private constructor(token: typeof made, driver: ConnectedDriver, template: string, parameters: readonly string[]) {
    super(token, template, parameters);
    this.#driver = driver;
    Object.freeze(this);
  }

  /** Read the collection or resource. */
  get(query?: Query, options?: SyncDriverOptions): RestResponse { return this.#inspect("GET", query, options); }
  /** Read the response headers. */
  head(query?: Query, options?: SyncDriverOptions): RestResponse { return this.#inspect("HEAD", query, options); }
  /** Read the methods that the device advertises for this route. */
  options(query?: Query, options?: SyncDriverOptions): RestResponse { return this.#inspect("OPTIONS", query, options); }

  #inspect(method: Method, query?: Query, options?: SyncDriverOptions): RestResponse {
    return raw(this.#driver, "rest_inspect", inspection(this, method, query), options, responseOf);
  }
}

/** The iControl REST driver over a connection, with the raw operations of the main entry. */
export class RestDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: RestOptions) { super("rest", connection, restOptions(options)); }

  /** A catalogued route. The parameters are in the order of the template. No I/O until a read. */
  route(template: string, ...parameters: string[]): Route { return routeOf(this, template, parameters); }

  /** Read the event counters of an iRule. */
  sampleRuleTiming(rule: string | ObjectPath, options?: SyncDriverOptions): TimingSample {
    return raw(this, "profile_timing_sample", { rule: String(rule) }, options, timingSampleOf);
  }

  /** Read the two legs of each connection to a listener port, from 0 to 65535. */
  sampleConnections(listenerPort: number, options?: SyncDriverOptions): ConnectionSample {
    return raw(this, "connection_sample", { listener_port: portOf(listenerPort) }, options, connectionSampleOf);
  }

  /**
   * Read a bounded live connection table across both legs. Every row must match each selector.
   * An out-of-scope reply throws `IntegrityError`.
   */
  lookupConnections(query: ConnectionLookup, options?: SyncDriverOptions): ConnectionLookupSample {
    return raw(this, "connection_lookup", lookupInput(query), options, connectionLookupOf);
  }

  /** Read one projection as a portable document for an offline SDK consumer. */
  inventoryDocument(request: InventoryRequest, options?: SyncDriverOptions): string {
    return raw(this, "rest_inventory", inventorySelection(request), options, inventoryDocument);
  }

  /** Capture a retained inventory set in one native wait. */
  inventorySet(requests: readonly InventoryRequest[], options?: SyncDriverOptions): InventorySet<SyncOptions, void> {
    return block(options, overInventorySet(this, inventoryCaptures(requests), options), syncInventorySetOf, SETTINGS);
  }

  /** Capture immutable projected inventory for a single revision. */
  inventorySnapshot(requests: readonly InventoryRequest[], options?: SyncDriverOptions): InventorySnapshot {
    return block(options, overInventory(this, inventoryCaptures(requests), options), inventorySnapshotOf, SETTINGS);
  }

  /** Read selected configuration fields and generations for discovery. */
  inventory(request: InventoryRequest, options?: SyncDriverOptions): RestInventory {
    return raw(this, "rest_inventory", inventorySelection(request), options, inventoryOf);
  }

  /** Reads owned RRD history from a verified member over trusted REST shell access. */
  rrdHistory(query: RrdQuery, options?: SyncDriverOptions): RrdSample {
    return blockRrdHistory(this, query, options);
  }

  /** Read the path of each application of the Declarative API. */
  declaredApplications(options?: SyncDriverOptions): DeclaredApplications {
    return raw(this, "declared_applications", {}, options, applicationsOf);
  }

  /** Read an application, such as `/Common/shop`, as it is now. */
  declaredApplication(application: string | ObjectPath, options?: SyncDriverOptions): DeclaredApplicationRead {
    return raw(this, "declared_application", { application: declaredPath(application).path }, options, readOf);
  }

  /** Find what prevents a plan on this device. This changes nothing. */
  checkDeclared({ previous, desired }: DeclaredPlan, options?: SyncDriverOptions): DeclaredCheck {
    return raw(this, "declared_check", { previous, desired }, options, checkOf);
  }
}

let writerOf: (driver: ConnectedDriver, options: (SyncDriverSettings & WriterOptions) | undefined) => TmshWriter;

/**
 * Changes a device through tmsh. `TmshDriver.writer` makes it. Each method sends its change one time. It does not read
 * the objects before or after, and it does not save the configuration. To save it, run
 * `{ verb: "save", component: "sys config" }`.
 */
export class TmshWriter {
  readonly #steps: WriterSteps;

  static { writerOf = (driver, options) => new TmshWriter(made, driver, options); }

  private constructor(
    token: typeof made, driver: ConnectedDriver, options: (DriverSettings & WriterOptions) | undefined,
  ) {
    onlyLibrary(token, "use driver.writer(options)");
    this.#steps = new WriterSteps(driver, options, blockDriver);
    Object.freeze(this);
  }

  /** Run one command, and give the text that tmsh wrote. */
  run(command: TmshCommand): string { return blockSteps(this.#steps.run(command)); }

  /** Run commands in one transaction. Each one must create, modify or delete one object. */
  transaction(commands: readonly TmshCommand[], mode: TmshMode): void {
    blockSteps(this.#steps.transaction(commands, mode));
  }

  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   */
  merge(configuration: string, mode: TmshMode): void { blockSteps(this.#steps.merge(configuration, mode)); }

  /**
   * Change the text of one object, as the `edit` command of tmsh does. If the text is the same, this gives false, and
   * the device gets no change. A merge does not remove a member of a list. Another user can change the object between
   * the read and the merge.
   *
   * @param edit Gets the text without the default values, and gives the new text.
   */
  edit(component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string): boolean {
    return blockSteps(this.#steps.edit(component, name, mode, edit));
  }
}

/** The tmsh driver over a connection, with the raw operations of the main entry. */
export class TmshDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: TmshOptions) { super("tmsh", connection, tmshOptions(options)); }

  /** Read any component of tmsh. */
  read(query: TmshQuery, options?: SyncDriverOptions): TmshOutput {
    return raw(this, "tmsh_read", { query: tmshQuery(query) }, options, frozen<TmshOutput>);
  }

  /** Inspect one verified TLS socket and attribute its live tuple over protected tmsh. */
  captureTLSListener(review: TLSListenerReview, caPem: string, options?: SyncDriverOptions): TLSListenerReceipt {
    return raw(this, "tmsh_tls_listener_receipt", tlsListenerRequest(review, caPem), options, frozen<TLSListenerReceipt>);
  }

  /** Run the exact reviewed native read and return its portable evidence. */
  captureTCPConnection(review: TCPConnectionReview, options?: SyncDriverOptions): TCPConnectionReceipt {
    const approved = checkedTCPReview(review);
    return raw(this, "tmsh_tcp_receipt", approved.request, options,
      (sample: RawTCPSample) => captureTCPReceipt(approved, sample));
  }

  /** Read an exact tuple and verify the physical member and running build. */
  exactTCPConnection(expected: DeviceIdentity, query: TCPTuple, options?: SyncDriverOptions): TCPSample {
    return raw(this, "tmsh_tcp_connection", tcpRequest(expected, query, { kind: "exact" }), options, tcpSampleOf);
  }

  /** Also verify the reviewed floating group on a protected management carrier. */
  ownedTCPConnection(expected: DeviceIdentity, query: TCPTuple, scope: TCPOwnerScope, options?: SyncDriverOptions): TCPSample {
    return raw(this, "tmsh_tcp_connection", tcpRequest(expected, query, tcpOwnerScope(scope)), options, tcpSampleOf);
  }

  /** Verify the named virtual and address binding and the local-only or floating ownership. */
  listenerTCPConnection(expected: DeviceIdentity, query: TCPTuple, scope: TCPListenerScope, options?: SyncDriverOptions): TCPSample {
    return raw(this, "tmsh_tcp_connection", tcpRequest(expected, query, tcpListenerScope(scope)), options, tcpSampleOf);
  }

  /** Make a writer that changes the device through tmsh. No I/O. */
  writer(options?: SyncDriverSettings & WriterOptions): TmshWriter { return writerOf(this, options); }
}

/** A driver over a `Connection`, for `Adaptor.open`. */
export type AdaptorDriver = DriverTree<RestDriver | TmshDriver | TmctlDriver | ArchiveDriver>;

/** One driver per authority. Legacy arrays use the ordered list rule. */
export type Drivers =
  | Readonly<Record<string, AdaptorDriver | readonly AdaptorDriver[]>>
  | ReadonlyMap<string, AdaptorDriver | readonly AdaptorDriver[]>;
