// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { FixtureAnswer, FixtureDevice } from "../adaptor/fixture.mjs";
import type { Providers } from "../adaptor/providers.mjs";
import type { DriverOptions } from "../adaptor/run.mjs";
import type {
  DeclaredApplicationRead, DeclaredApplications, DeclaredCheck, DeclaredPlan, Route, TmshOutput, TmshQuery, TmshWriter,
} from "../driver/index.mjs";
import type { ObjectPath } from "../model/index.mjs";
import type { ConnectionSample, TimingSample } from "../profile/index.mjs";
import type { SecretToken } from "../secret/index.mjs";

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
 * Whom an HTTPS connection trusts. `caFile` or `caPem` gives your own certificate authorities, such as that of your
 * company, with one or more certificates. Then only those are trusted. The open of the adaptor fails with the code
 * `bigip.connection.ca` if you give both, or one of them with `verifyTls: false`, or if there is no certificate.
 *
 * The first call fails with the code `bigip.transport.certificate` if the certificate of the device is not trusted, or
 * does not have the name or the address that you connect to in its subject alternative name. The certificate that a new
 * BIG-IP makes for itself normally does not have it, so it fails also as its own authority.
 */
export interface HttpsOptions {
  /** False only for a lab. The connection then carries no secret. */
  verifyTls?: boolean | undefined;
  /** The path of a PEM file. */
  caFile?: string | undefined;
  /** PEM text. */
  caPem?: string | undefined;
}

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
  /**
   * HTTPS to a management authority, such as `bigip.example:443`, for one account. The certificate of the device must
   * come from a public certificate authority, or from those in the options.
   */
  static https(authority: string, account: string, options?: HttpsOptions): Connection;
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
  tmui?: TmuiDriver | null | undefined;
  /** A carrier of the `/mgmt/tm/asm` routes, such as `Connection.asmShell(shell)`. */
  asm?: Connection | null | undefined;
  /** A shell of the same device, for ZoneRunner. */
  shell?: Connection | null | undefined;
}

/** Read-only driver of an archive (UCS, SCF or QKView) over a `Connection.file` or a `Connection.bytes`. */
export class ArchiveDriver {
  #private;
  /**
   * @param options `format` is the expected format; without it, the driver infers the format. `passphrase` is the token
   * of an encrypted UCS: the resolver of the providers gives its value for each read that needs it.
   */
  constructor(connection: Connection, options?: { format?: ArchiveFormat | undefined; passphrase?: SecretToken | undefined });
  readonly connection: Connection;
}

/**
 * The iControl REST driver. The `tmui` option is the tmui driver of the same device, for the items that only the
 * Configuration utility writes.
 *
 * A program can also use the driver without an adaptor. Each such method takes the `providers`, whose credentials
 * function gives the password of the account, and `{ signal }`. It rejects with a `BindingError` if a request fails or
 * the device changes during the read.
 *
 * @example
 * ```ts
 * const driver = new RestDriver(Connection.https("bigip.example:443", "admin"));
 * const providers = Providers.inMemory().credentials((authority, account) => vault.password(authority, account));
 * const response = await driver.route("/mgmt/tm/sys/version").get({}, { providers });
 * ```
 */
export class RestDriver {
  #private;
  constructor(connection: Connection, options?: { tmui?: TmuiDriver | null | undefined });
  readonly connection: Connection;
  /** A catalogued route. The parameters are in the order of the template. Do not escape them. No I/O until a read. */
  route(template: string, ...parameters: string[]): Route;
  /** Read the event counters of an iRule. All the counters come from one device. */
  sampleRuleTiming(rule: string | ObjectPath, options?: DriverOptions): Promise<TimingSample>;
  /** Read the two legs of each connection to a listener port, from 0 to 65535. */
  sampleConnections(listenerPort: number, options?: DriverOptions): Promise<ConnectionSample>;
  /** Read the path of each application of the Declarative API. */
  declaredApplications(options?: DriverOptions): Promise<DeclaredApplications>;
  /** Read an application, such as `/Common/shop`, as it is now. */
  declaredApplication(application: string | ObjectPath, options?: DriverOptions): Promise<DeclaredApplicationRead>;
  /** Find what prevents a plan on this device. This changes nothing. */
  checkDeclared(plan: DeclaredPlan, options?: DriverOptions): Promise<DeclaredCheck>;
}

/**
 * The tmsh driver over a `Connection.ssh` or a `Connection.shellOverRest`.
 *
 * A program can also use the driver without an adaptor: `read` reads any component, and `writer` changes the device.
 * The `providers` are as for a `RestDriver`. Only SSH can write a secret with `writer`.
 */
export class TmshDriver {
  #private;
  constructor(connection: Connection, options?: TmshOptions);
  readonly connection: Connection;
  /**
   * Read any component of tmsh: its configuration, its state or its manual page.
   *
   * @throws `TypeError` if a field of the query is not correct.
   * @throws `BindingError` if the query is not valid, or tmsh refuses it.
   */
  read(query: TmshQuery, options?: DriverOptions): Promise<TmshOutput>;
  /**
   * Make a writer that changes the device through tmsh. No I/O.
   *
   * @param options `limitSeconds` is the longest time for one change, and is 30 by default. Over iControl REST, a
   * request also has the limit of its connection. The resolver of the `providers` gives the value of each `SecretToken`.
   */
  writer(options?: { limitSeconds?: number | undefined; providers?: Providers | null | undefined }): TmshWriter;
}

/** The tmctl statistics driver over a shell connection. */
export class TmctlDriver {
  #private;
  constructor(connection: Connection);
  readonly connection: Connection;
}

/** A driver of configuration: of one authority of an `Estate`, for example. */
export type Driver = ArchiveDriver | RestDriver | TmshDriver;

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
 * each `RestRequest`, and decodes and checks each answer, in this process.
 *
 * `Connection.exchange(exchange)` takes it. If your function fails, the result is not known. For a raw operation of a
 * driver, its error is `cause` of the `BindingError`, and its text is not in the message.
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
   * @param options Give `verifiesTls: true` if `send` verifies the certificate of the appliance. The library sends a
   * secret only through an exchange that does, because another host could read it.
   */
  constructor(send: RestSender, options?: { verifiesTls?: boolean | undefined });
  /** True if the function verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls: boolean;
}
