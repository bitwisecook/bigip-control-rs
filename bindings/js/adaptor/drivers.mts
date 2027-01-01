// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers of Adaptor.open: their types, their form for the native module, and the raw operations of a driver.

import { CachedDriver, ListDriver } from "../driver/composition.mjs";
import type { DriverTree } from "../driver/composition.mjs";
import { rrdSampleOf, rrdSelection } from "../driver/rrd.mjs";
import type { RawRrdHistory, RawRrdQuery, RrdQuery, RrdSample } from "../driver/rrd.mjs";
import { connectionOf } from "../transport/options.mjs";
import type { ConnectedDriver, TmctlDriver } from "../transport/options.mjs";
import { specOf } from "../transport/connection.mjs";
import type { Connection } from "../transport/connection.mjs";
import type { ArchiveDriver, RestDriver, TmshDriver } from "../transport/transport.mjs";
import type { SecretSource, SecretValue } from "../secret/index.mjs";
import { asyncInSync, block, envelope, host, isAsyncFunction, native, openEnvelope, wait } from "./call.mjs";
import type { Finish, Start } from "./call.mjs";
import { argumentError, localError } from "./errors.mjs";
import type { HostFunction, InventoryCapture, InventorySetHandle, InventorySnapshotHandle, RawConnection, RawDriver, RawLeafDriver } from "./host.mjs";
import { fixtureHandle } from "./fixture.mjs";
import type { DriverOptions, SyncOptions } from "./run.mjs";

/** One driver tree for an authority opened by the asynchronous adaptor. */
export type AdaptorDriver = DriverTree<RestDriver | TmshDriver | TmctlDriver | ArchiveDriver>;

/** One driver per authority. Legacy arrays use the ordered list rule. */
export type Drivers =
  | Readonly<Record<string, AdaptorDriver | readonly AdaptorDriver[]>>
  | ReadonlyMap<string, AdaptorDriver | readonly AdaptorDriver[]>;

/** The password of an account: text, bytes or a `SecretValue`, or null if the function does not have it. */
export type Credential = string | Uint8Array | SecretValue | null;

/** Gives the password of an account of an authority. */
export type CredentialsFunction = (authority: string, account: string) => Credential | PromiseLike<Credential>;

/** The functions of the program that a driver asks for a password and for a secret. */
export interface DriverSettings {
  /**
   * Gives the password of an account. The driver calls it at each login, so a rotation needs no new connection. Null
   * fails the login with `bigip.credentials.failed`.
   */
  credentials?: CredentialsFunction | null | undefined;
  /** Gives the value of each `SecretToken`. The driver calls it just before the send. */
  secrets?: SecretSource | null | undefined;
}

/** A connection in the form of the entry. An exchange becomes the function that the native module calls. */
function nativeConnection(connection: Connection, sync: boolean): RawConnection {
  const spec = specOf(connection);
  switch (spec.kind) {
    case "https": return ["https", spec.authority, spec.account, spec.verifyTls, spec.caFile, spec.caPem];
    case "ssh": return ["ssh", spec.authority, spec.account, spec.knownHosts];
    case "shellOverRest": return ["shell", nativeConnection(spec.inner, sync)];
    case "asmShell": return ["asm", nativeConnection(spec.inner, sync)];
    case "file": return ["file", spec.path];
    case "bytes": return ["bytes", spec.name, spec.content];
    case "fixture": return ["fixture", fixtureHandle(spec.device)];
    case "account": return ["account", nativeConnection(spec.inner, sync), spec.account];
    case "exchange":
      if (sync && isAsyncFunction(spec.send)) throw asyncInSync("exchange");
      return ["exchange", host().exchange(spec.send, sync), spec.verifiesTls];
  }
}

function nativeDriver(driver: ConnectedDriver, sync: boolean): RawLeafDriver {
  const over = connectionOf(driver);
  if (over === undefined) throw argumentError("a driver is a RestDriver, TmshDriver, TmctlDriver or ArchiveDriver");
  if (over.kind === "tmui") throw argumentError("a TmuiDriver is the tmui option of a RestDriver or a TmshDriver");
  const optional = (connection: Connection | null): RawConnection | null =>
    (connection === null ? null : nativeConnection(connection, sync));
  return [over.kind, nativeConnection(over.connection, sync), optional(over.tmui?.connection ?? null),
    optional(over.asm), optional(over.shell), over.format, over.passphrase?.secret ?? null,
    over.passphrase?.source ?? null, over.passphrase?.version ?? null, over.name];
}

/** The names of the settings that each call over a driver takes. */
export const SETTINGS: readonly string[] = ["secrets", "credentials"];

/** The resolver and the credentials function of the settings as the native module calls them, each of them or null. */
export function nativeSettings(
  settings: DriverSettings | null | undefined, sync: boolean,
): [resolver: HostFunction | null, credentials: HostFunction | null] {
  const secrets = settings?.secrets ?? null;
  const resolve = secrets === null || typeof secrets === "function" ? secrets : secrets.resolve;
  if (secrets !== null && typeof resolve !== "function") {
    throw argumentError("secrets is a resolver with resolve(lookup), or a function");
  }
  if (sync && isAsyncFunction(resolve)) throw asyncInSync("resolver");
  const password = settings?.credentials ?? null;
  if (password !== null && typeof password !== "function") throw argumentError("credentials is a function");
  if (sync && isAsyncFunction(password)) throw asyncInSync("credentials function");
  return [
    resolve === null ? null : host().resolver(resolve === secrets ? resolve : resolve.bind(secrets), sync),
    password === null ? null : host().credentials(password, sync),
  ];
}

type ByAuthority<D> = Readonly<Record<string, D>> | ReadonlyMap<string, D>;

type DriversBy<D> = ByAuthority<D | readonly D[]>;

function entriesOf<D>(drivers: ByAuthority<D>): Iterable<readonly [string, D]> {
  return drivers instanceof Map ? drivers : Object.entries(drivers ?? {});
}

function composedDriver(driver: DriverTree<ConnectedDriver>, sync: boolean): RawDriver {
  if (driver instanceof ListDriver) {
    return ["list", driver.rule, driver.children.map(child => composedDriver(child, sync))];
  }
  if (driver instanceof CachedDriver) {
    return ["cached", composedDriver(driver.driver, sync), driver.maxAgeMilliseconds, driver.maxBytes];
  }
  return nativeDriver(driver, sync);
}

/** Serialises one driver tree per authority. */
export function nativeDrivers<D extends ConnectedDriver>(
  drivers: DriversBy<DriverTree<D>>, sync: boolean,
): readonly (readonly [string, RawDriver])[] {
  return [...entriesOf(drivers)].map(([authority, value]) => {
    const driver = Array.isArray(value) ? legacyList(String(authority), value) : value as DriverTree<D>;
    return [String(authority), composedDriver(driver, sync)];
  });
}

function legacyList<D extends ConnectedDriver>(authority: string, children: readonly DriverTree<D>[]): DriverTree<D> {
  if (children.length === 0) throw localError("invalid", "bigip.adaptor.drivers", `${authority} has no driver`);
  return children.length === 1 ? children[0]! : new ListDriver(children, "ordered");
}

/** Starts one raw operation on the connection of a driver. */
export function overDriver(
  driver: ConnectedDriver, operation: string, input: unknown, options: DriverSettings | null | undefined,
): Start<string> {
  return (sync, call) => native().driverInvoke(sync, call, nativeDriver(driver, sync),
    ...nativeSettings(options, sync), envelope(operation, input));
}

/** Captures several projected collections through one native driver and one wait. */
export function overInventory(
  driver: ConnectedDriver, requests: readonly InventoryCapture[], options: DriverSettings | undefined,
): Start<InventorySnapshotHandle> {
  return (sync, call) => native().inventorySnapshot(sync, call, nativeDriver(driver, sync),
    ...nativeSettings(options, sync), requests);
}

/** Captures the initial revision of a retained native inventory set. */
export function overInventorySet(
  driver: ConnectedDriver, requests: readonly InventoryCapture[], options: DriverSettings | undefined,
): Start<InventorySetHandle> {
  return (sync, call) => native().inventorySet(sync, call, nativeDriver(driver, sync),
    ...nativeSettings(options, sync), requests);
}

/** Starts one operation of a connected estate, with one driver for each authority. */
export function overDrivers(
  drivers: ByAuthority<ConnectedDriver>, operation: string, input: unknown, options: DriverSettings,
): Start<string> {
  return (sync, call) => native().driversInvoke(sync, call,
    [...entriesOf(drivers)].map(([authority, driver]) => [String(authority), nativeDriver(driver, sync)]),
    ...nativeSettings(options, sync), envelope(operation, input));
}

/** Reads the reply of a raw operation. Its error is `maybe-delivered` if the reply does not say how far it came. */
export const reply = <T, R>(finish: (value: T) => R): Finish<string, R> =>
  (text, failure) => finish(openEnvelope<T>(text, failure, "maybe-delivered"));

/** One raw operation of a driver, for the main entry. */
export const waitDriver = async <T, R>(
  driver: ConnectedDriver, operation: string, input: unknown, options: DriverOptions | undefined,
  finish: (value: T) => R,
): Promise<R> => wait(options, overDriver(driver, operation, input, options), reply(finish), SETTINGS);

/** One raw operation of a driver, for the sync entry. */
export const blockDriver = <T, R>(
  driver: ConnectedDriver, operation: string, input: unknown, options: (DriverSettings & SyncOptions) | undefined,
  finish: (value: T) => R,
): R => block(options, overDriver(driver, operation, input, options), reply(finish), SETTINGS);

/** Starts the typed native RRD read. The selection owns the requested timestamps at dispatch. */
function overRrdHistory(
  driver: ConnectedDriver, selection: RawRrdQuery, options: DriverSettings | undefined,
): Start<RawRrdHistory> {
  return (sync, call) => native().driverRrdHistory(sync, call, nativeDriver(driver, sync),
    ...nativeSettings(options, sync), selection);
}

export async function waitRrdHistory(
  driver: ConnectedDriver, query: RrdQuery, options: DriverOptions | undefined,
): Promise<RrdSample> {
  const selection = rrdSelection(query);
  return wait(options, overRrdHistory(driver, selection, options), history => rrdSampleOf(selection, history), SETTINGS);
}

export function blockRrdHistory(
  driver: ConnectedDriver, query: RrdQuery, options: (DriverSettings & SyncOptions) | undefined,
): RrdSample {
  const selection = rrdSelection(query);
  return block(options, overRrdHistory(driver, selection, options), history => rrdSampleOf(selection, history), SETTINGS);
}
