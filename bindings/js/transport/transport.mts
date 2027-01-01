// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers over a connection. RestDriver and TmshDriver also have the raw operations, which need no adaptor.

import { wait } from "../adaptor/call.mjs";
import { overInventory, overInventorySet, SETTINGS, waitDriver, waitRrdHistory } from "../adaptor/drivers.mjs";
import type { DriverSettings } from "../adaptor/drivers.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import type { DriverOptions } from "../adaptor/run.mjs";
import { inventoryCaptures, inventoryDocument, inventoryOf, inventorySelection, inventorySnapshotOf, inventorySetOf } from "../driver/inventory.mjs";
import type { InventoryRequest, InventorySet, InventorySnapshot, RestInventory } from "../driver/inventory.mjs";
import type { RrdQuery, RrdSample } from "../driver/rrd.mjs";
import { applicationsOf, checkOf, declaredPath, readOf } from "../driver/declared.mjs";
import type {
  DeclaredApplicationRead, DeclaredApplications, DeclaredCheck, DeclaredPlan,
} from "../driver/declared.mjs";
import { routeOf } from "../driver/rest.mjs";
import type { Route } from "../driver/rest.mjs";
import { tmshQuery, writerOf } from "../driver/tmsh.mjs";
import type { TmshOutput, TmshQuery, TmshWriter, WriterOptions } from "../driver/tmsh.mjs";
import { tlsListenerRequest } from "../driver/tls-listener-receipt.mjs";
import type { TLSListenerReceipt, TLSListenerReview } from "../driver/tls-listener-receipt.mjs";
import { captureTCPReceipt, checkedTCPReview } from "../driver/tcp-receipt.mjs";
import type { TCPConnectionReceipt, TCPConnectionReview } from "../driver/tcp-receipt.mjs";
import type { RawTCPSample } from "../driver/tcp.mjs";
import { tcpListenerScope, tcpOwnerScope, tcpRequest, tcpSampleOf } from "../driver/tcp.mjs";
import type { TCPListenerScope, TCPOwnerScope, TCPSample, TCPTuple } from "../driver/tcp.mjs";
import { frozen, optionsOf } from "../internal.mjs";
import type { ObjectPath } from "../model/index.mjs";
import { connectionLookupOf, connectionSampleOf, lookupInput, timingSampleOf } from "../profile/profile.mjs";
import type { ConnectionLookup, ConnectionLookupSample, ConnectionSample, DeviceIdentity, TimingSample } from "../profile/profile.mjs";
import type { SecretToken } from "../secret/index.mjs";
import type { Connection } from "./connection.mjs";
import { ConnectedDriver } from "./options.mjs";
import type { ArchiveFormat, NameOption, TmuiDriver } from "./options.mjs";

/** The options of a `TmshDriver` over a connection. */
export interface TmshOptions extends NameOption {
  /** The tmui driver of the same device, for the items that only the Configuration utility writes. */
  tmui?: TmuiDriver | null | undefined;
  /** A carrier of the `/mgmt/tm/asm` routes, such as `Connection.asmShell(shell)`. */
  asm?: Connection | null | undefined;
  /** A shell of the same device, for ZoneRunner. */
  shell?: Connection | null | undefined;
}

/** The options of an `ArchiveDriver`. */
export interface ArchiveOptions extends NameOption {
  /** Expected format. Without it, the driver infers the format. */
  format?: ArchiveFormat | undefined;
  /** Token of an encrypted UCS. The resolver in `secrets` gives its value for each read that needs it. */
  passphrase?: SecretToken | undefined;
}

/** The options of a `RestDriver`. */
export interface RestOptions extends NameOption {
  /** The tmui driver of the same device, for the items that only the Configuration utility writes. */
  tmui?: TmuiDriver | null | undefined;
}

export const restOptions = (options: RestOptions | undefined) => optionsOf(options, ["name", "tmui"]);
export const tmshOptions = (options: TmshOptions | undefined) => optionsOf(options, ["name", "tmui", "asm", "shell"]);

export function portOf(port: number): number {
  if (!Number.isInteger(port) || port < 0 || port > 65535) {
    throw rangeError("listenerPort must be an integer from 0 to 65535");
  }
  return port;
}

/** Read-only driver of an archive (UCS, SCF or QKView) over a `Connection.file` or a `Connection.bytes`. */
export class ArchiveDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: ArchiveOptions) {
    super("archive", connection, optionsOf(options, ["name", "format", "passphrase"]));
  }
}

/**
 * The iControl REST driver.
 *
 * A program can also use the driver without an adaptor. Each such method takes `credentials`, a function
 * that gives the password of the account, `secrets` and `signal`. It rejects with a `BigipError` if a request fails or
 * the device changes during the read.
 *
 * @example
 * ```ts
 * const driver = new RestDriver(Connection.https("bigip.example:443", "admin"));
 * const credentials = (authority: string, account: string) => vault.password(authority, account);
 * const response = await driver.route("/mgmt/tm/sys/version").get({}, { credentials });
 * ```
 */
export class RestDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: RestOptions) { super("rest", connection, restOptions(options)); }

  /** A catalogued route. The parameters are in the order of the template. Do not escape them. No I/O until a read. */
  route(template: string, ...parameters: string[]): Route { return routeOf(this, template, parameters); }

  /** Read the event counters of an iRule. All the counters come from one device. */
  async sampleRuleTiming(rule: string | ObjectPath, options?: DriverOptions): Promise<TimingSample> {
    return waitDriver(this, "profile_timing_sample", { rule: String(rule) }, options, timingSampleOf);
  }

  /** Read the two legs of each connection to a listener port, from 0 to 65535. */
  async sampleConnections(listenerPort: number, options?: DriverOptions): Promise<ConnectionSample> {
    return waitDriver(this, "connection_sample", { listener_port: portOf(listenerPort) }, options, connectionSampleOf);
  }

  /**
   * Read a bounded live connection table across both legs. Every row must match each selector.
   * An out-of-scope reply throws `IntegrityError`. Pass `options.signal` to cancel the read.
   */
  async lookupConnections(query: ConnectionLookup, options?: DriverOptions): Promise<ConnectionLookupSample> {
    return waitDriver(this, "connection_lookup", lookupInput(query), options, connectionLookupOf);
  }

  /** Read one projection as a portable document for an offline SDK consumer. */
  async inventoryDocument(request: InventoryRequest, options?: DriverOptions): Promise<string> {
    return waitDriver(this, "rest_inventory", inventorySelection(request), options, inventoryDocument);
  }

  /** Capture a retained inventory set in one cancellable native wait. */
  async inventorySet(requests: readonly InventoryRequest[], options?: DriverOptions): Promise<InventorySet> {
    return wait(options, overInventorySet(this, inventoryCaptures(requests), options), inventorySetOf, SETTINGS);
  }

  /** Capture immutable projected inventory for a single revision. */
  async inventorySnapshot(requests: readonly InventoryRequest[], options?: DriverOptions): Promise<InventorySnapshot> {
    return wait(options, overInventory(this, inventoryCaptures(requests), options), inventorySnapshotOf, SETTINGS);
  }

  /** Read selected configuration fields and generations for discovery. */
  async inventory(request: InventoryRequest, options?: DriverOptions): Promise<RestInventory> {
    return waitDriver(this, "rest_inventory", inventorySelection(request), options, inventoryOf);
  }

  /** Reads owned RRD history from a verified member over trusted REST shell access. */
  async rrdHistory(query: RrdQuery, options?: DriverOptions): Promise<RrdSample> {
    return waitRrdHistory(this, query, options);
  }

  /** Read the path of each application of the Declarative API. */
  async declaredApplications(options?: DriverOptions): Promise<DeclaredApplications> {
    return waitDriver(this, "declared_applications", {}, options, applicationsOf);
  }

  /** Read an application, such as `/Common/shop`, as it is now. */
  async declaredApplication(application: string | ObjectPath, options?: DriverOptions): Promise<DeclaredApplicationRead> {
    return waitDriver(this, "declared_application", { application: declaredPath(application).path }, options, readOf);
  }

  /** Find what prevents a plan on this device. This changes nothing. */
  async checkDeclared({ previous, desired }: DeclaredPlan, options?: DriverOptions): Promise<DeclaredCheck> {
    return waitDriver(this, "declared_check", { previous, desired }, options, checkOf);
  }
}

/**
 * The tmsh driver over a `Connection.ssh` or a `Connection.shellOverRest`.
 *
 * A program can also use the driver without an adaptor: `read` reads any component, and `writer` changes the device.
 * The options are as for a `RestDriver`. Only SSH can write a secret with `writer`.
 */
export class TmshDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: TmshOptions) { super("tmsh", connection, tmshOptions(options)); }

  /**
   * Read any component of tmsh: its configuration, its state or its manual page.
   *
   * @throws `InvalidError` if a field of the query is not correct.
   * @throws `BigipError` if the query is not valid, or tmsh refuses it.
   */
  async read(query: TmshQuery, options?: DriverOptions): Promise<TmshOutput> {
    return waitDriver(this, "tmsh_read", { query: tmshQuery(query) }, options, frozen<TmshOutput>);
  }

  /** Inspect one verified TLS socket and attribute its live tuple over protected tmsh. */
  async captureTLSListener(review: TLSListenerReview, caPem: string, options?: DriverOptions): Promise<TLSListenerReceipt> {
    return waitDriver(this, "tmsh_tls_listener_receipt", tlsListenerRequest(review, caPem), options, frozen<TLSListenerReceipt>);
  }

  /** Run the exact reviewed native read and return its portable evidence. */
  async captureTCPConnection(review: TCPConnectionReview, options?: DriverOptions): Promise<TCPConnectionReceipt> {
    const approved = checkedTCPReview(review);
    return waitDriver(this, "tmsh_tcp_receipt", approved.request, options,
      (sample: RawTCPSample) => captureTCPReceipt(approved, sample));
  }

  /** Read an exact tuple and verify the physical member and running build. */
  async exactTCPConnection(expected: DeviceIdentity, query: TCPTuple, options?: DriverOptions): Promise<TCPSample> {
    return waitDriver(this, "tmsh_tcp_connection", tcpRequest(expected, query, { kind: "exact" }), options, tcpSampleOf);
  }

  /** Also verify the reviewed floating group on a protected management carrier. */
  async ownedTCPConnection(expected: DeviceIdentity, query: TCPTuple, scope: TCPOwnerScope, options?: DriverOptions): Promise<TCPSample> {
    return waitDriver(this, "tmsh_tcp_connection", tcpRequest(expected, query, tcpOwnerScope(scope)), options, tcpSampleOf);
  }

  /** Verify the named virtual and address binding and the local-only or floating ownership. */
  async listenerTCPConnection(expected: DeviceIdentity, query: TCPTuple, scope: TCPListenerScope, options?: DriverOptions): Promise<TCPSample> {
    return waitDriver(this, "tmsh_tcp_connection", tcpRequest(expected, query, tcpListenerScope(scope)), options, tcpSampleOf);
  }

  /**
   * Make a writer that changes the device through tmsh. No I/O. The resolver in `secrets` gives the value of each
   * `SecretToken`.
   */
  writer(options?: DriverSettings & WriterOptions): TmshWriter { return writerOf(this, options); }
}
