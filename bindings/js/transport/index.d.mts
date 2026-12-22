// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { FixtureAnswer, FixtureDevice } from "../adaptor/fixture.mjs";
import type { SecretSource, SecretToken } from "../secret/index.mjs";

/** Archive formats. */
export type ArchiveFormat = "scf" | "ucs" | "qkview";

/** What an exchange of the main entry gives. A sync or an async function is correct. */
export type ExchangeAnswer = Response | RestAnswer | FixtureAnswer;

/** An exchange of the main entry: an object with `send(request)`. `send` can return a Promise. */
export interface ExchangeLike {
  send(request: RestRequest): ExchangeAnswer | PromiseLike<ExchangeAnswer>;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/** The kind of a connection. */
export type ConnectionKind = "https" | "ssh" | "shellOverRest" | "asmShell" | "file" | "bytes" | "fixture" | "exchange";

/**
 * The transport to one authority. It holds no password: at each login the driver asks the credentials function of
 * `Providers`. A driver takes a connection.
 *
 * @example
 * ```ts
 * const https = Connection.https("bigip.example:443", "admin");
 * const drivers = [new RestDriver(https), new TmshDriver(Connection.shellOverRest(https))];
 * const providers = Providers.inMemory().credentials((authority, account) => vault.password(authority, account));
 * await using adaptor = await Adaptor.open({ "east-a": drivers }, { providers });
 * ```
 */
export class Connection {
  private constructor();
  /** HTTPS to a management authority, such as `bigip.example:443`, for one account. */
  static https(authority: string, account: string, options?: { verifyTls?: boolean }): Connection;
  /**
   * SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with an OpenSSH
   * known-hosts file. The first connection to a new host records its key; a changed key fails.
   */
  static ssh(authority: string, account: string, knownHosts: string): Connection;
  /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
  static shellOverRest(https: Connection): Connection;
  /** The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option of a `TmshDriver`. */
  static asmShell(shell: Connection): Connection;
  /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
  static file(path: string): Connection;
  /** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
  static bytes(name: string, content: Uint8Array): Connection;
  /** The fixture device, for tests: iControl REST and tmsh. */
  static fixture(device: FixtureDevice): Connection;
  /**
   * iControl REST through your exchange, which adds the credentials itself: an `Exchange`, an object with
   * `send(request)` and `verifiesTls`, or a function that sends one request. It runs in this process.
   */
  static exchange(
    exchange: Exchange | ExchangeLike | ((request: RestRequest) => ExchangeAnswer | PromiseLike<ExchangeAnswer>),
  ): Connection;
  /**
   * A copy of the connection for another account. A driver reads the roles of the account at the first qualify, and
   * refuses what they do not permit. HTTPS and SSH log in as it.
   */
  withAccount(account: string): Connection;
  readonly kind: ConnectionKind;
  /** The authority of an HTTPS or SSH connection, or of the connection under it, or null. */
  readonly authority: string | null;
  /** The account, or null. */
  readonly account: string | null;
  toJSON(): { kind: ConnectionKind; authority: string | null; account: string | null };
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a `RestDriver` or a `TmshDriver`. */
export class TmuiDriver {
  #private;
  constructor(connection: Connection);
  readonly connection: Connection;
}

/** The options of a `TmshDriver` over a connection. */
export interface TmshOptions {
  /** The tmui driver of the same device, for the items that only the Configuration utility writes. */
  tmui?: TmuiDriver | null;
  /** A carrier of the `/mgmt/tm/asm` routes, such as `Connection.asmShell(shell)`. */
  asm?: Connection | null;
  /** A shell of the same device, for ZoneRunner. */
  shell?: Connection | null;
}

/**
 * Read-only driver of an archive (UCS, SCF or QKView). Over a `Connection.file` or a `Connection.bytes`, it is for
 * `Adaptor.open`: without a format it infers one, and the resolver of the providers gives the passphrase for each read
 * of an encrypted UCS. With a path and options, it is for the bridge: the default format is `scf`, and the passphrase
 * decrypts a UCS.
 */
export class ArchiveDriver {
  #private;
  constructor(connection: Connection, options?: { format?: ArchiveFormat; passphrase?: SecretToken });
  constructor(path: string, options?: { format?: ArchiveFormat; passphrase?: string });
  /** The connection, or null for a driver with settings. */
  readonly connection: Connection | null;
}

/** Settings of a driver for the bridge. The defaults are port 443, TLS verification and a timeout of 30 seconds. */
export interface RestOptions {
  host: string;
  username: string;
  password: string;
  port?: number;
  verifyTLS?: boolean;
  timeoutSeconds?: number;
  /** Gets the value of a token for tmsh writer commands. */
  secrets?: SecretSource | null;
}

/**
 * The iControl REST driver. Over a connection, it is for `Adaptor.open`, and the `tmui` option is the tmui driver of
 * the same device. With `RestOptions`, it is for the bridge.
 */
export class RestDriver {
  #private;
  constructor(connection: Connection, options?: { tmui?: TmuiDriver | null });
  constructor(options: RestOptions);
  /** The connection, or null for a driver with settings. */
  readonly connection: Connection | null;
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
}

/**
 * The tmsh driver. Over a connection, it is for `Adaptor.open`, with the options `tmui`, `asm` and `shell`.
 * `TmshDriver.overSSH` and `TmshDriver.overREST` are for the bridge: only SSH can write a secret there.
 */
export class TmshDriver {
  #private;
  constructor(connection: Connection, options?: TmshOptions);
  static overSSH(
    options: Pick<RestOptions, "host" | "username" | "password" | "port" | "secrets"> & { knownHosts: string },
  ): TmshDriver;
  /** Run tmsh over HTTPS, for the bridge. */
  static overREST(driver: RestDriver): TmshDriver;
  /** The connection, or null for a driver with settings. */
  readonly connection: Connection | null;
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
}

/** The tmctl statistics driver over a shell connection, for `Adaptor.open`. */
export class TmctlDriver {
  #private;
  constructor(connection: Connection);
  readonly connection: Connection;
}

/** Drivers of the bridge. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

/** Drivers that an adaptor can use. */
export type AnyDriver = Driver | Exchange;

/** Result of a read. An `Exchange` gives a Promise, and a driver of the library gives the value. */
export type Read<D extends AnyDriver, T> = D extends Exchange ? Promise<T> : T;

/** One iControl REST request for an `Exchange`. `console.log` does not show its body. */
export class RestRequest {
  private constructor();
  readonly method: string;
  /** Path and query, without the host. */
  readonly target: string;
  /** Headers, without credentials. */
  readonly headers: Readonly<Record<string, string>>;
  /**
   * Body, or null for a read. It can contain the value of a secret, so do not log it. The library overwrites this
   * array after the driver gives its answer. It is a `Uint8Array` that `fetch` accepts as a body.
   */
  readonly body: ReturnType<typeof Uint8Array.of> | null;
}

/** Answer of the device, for each status. A `Response` from `fetch` is also an answer. */
export interface RestAnswer {
  readonly status: number;
  /**
   * A record can have an array for a header that occurs more than one time, as `headers` of `http.IncomingMessage`
   * does.
   */
  readonly headers?: Iterable<readonly [string, string]> | Readonly<Record<string, string | readonly string[] | undefined>>;
  readonly body?: string | Uint8Array | ArrayBuffer | null;
}

/** Sends one request. It adds the credentials and sends the request one time. Use a time limit for each request. */
export type RestSender = (request: RestRequest) => Response | RestAnswer | Promise<Response | RestAnswer>;

/**
 * An exchange that you write, with your own HTTP client: it sends one request and gives the answer. The library makes
 * each `RestRequest`, and decodes and checks each answer. The library operates in this process, and not in a bridge
 * process.
 *
 * `Connection.exchange(exchange)` takes it, for `Adaptor.open`. The older `createClient().adaptor({ driver })` also
 * takes it: each read of that adaptor gives a Promise, because your function can be `async`. If your function fails,
 * the result is not known. Its error is `cause` of the `BindingError` or the `SecretError`, and its text is not in
 * their message.
 *
 * An `Estate` needs a driver of the library.
 *
 * @example
 * ```ts
 * const exchange = new Exchange(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { verifiesTls: true });
 * await using adaptor = await Adaptor.open({ east: new RestDriver(Connection.exchange(exchange)) });
 * ```
 */
export class Exchange {
  #private;
  /**
   * @param send Function that sends one request.
   * @param options `secrets` is the resolver for tmsh writer commands. Give `verifiesTls: true` if `send` verifies the
   * certificate of the appliance. The library sends a secret only through an exchange that does, because another host
   * could read it.
   * @throws `Error` if the package has no native module for this platform.
   */
  constructor(send: RestSender, options?: { secrets?: SecretSource | null; verifiesTls?: boolean });
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
  /** True if the function verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls: boolean;
}
