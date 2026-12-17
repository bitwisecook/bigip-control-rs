// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { SecretSource } from "../secret/index.mjs";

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

/** One iControl REST request for a `CustomRestDriver`. `console.log` does not show its body. */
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
 * A driver that you write, with your own HTTP client. The library makes each `RestRequest`, and decodes and checks
 * each answer. The library operates in this process, and not in a bridge process.
 *
 * Each read of an `Adaptor` with this driver gives a Promise, because your function can be `async`. If your function
 * fails, the result is not known. Its error is `cause` of the `BindingError` or the `SecretError`, and its text is not
 * in their message.
 *
 * An `Estate` and `Adaptor.applyDeclared` need a driver of the library.
 *
 * @example
 * ```ts
 * const driver = new CustomRestDriver(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { secrets: new EnvSecretResolver(), verifiesTls: true });
 * const adaptor = createClient().adaptor({ authority: "east", driver });
 * const members = await adaptor.pool("/Common/web").members;
 * ```
 */
export class CustomRestDriver {
  #private;
  /**
   * @param send Function that sends one request.
   * @param options `secrets` is the resolver for `Adaptor.writeSecret`. Give `verifiesTls: true` if `send` verifies the
   * certificate of the appliance. The library sends a secret only through a driver that does, because another host could
   * read it.
   * @throws `Error` if the package has no native module for this platform.
   */
  constructor(send: RestSender, options?: { secrets?: SecretSource | null; verifiesTls?: boolean });
  /** Resolver that gets the value of a token. `console.log` does not show it. */
  readonly secrets: SecretSource | null;
  /** True if the function verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls: boolean;
}
