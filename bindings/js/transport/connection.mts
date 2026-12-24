// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The connection: the transport to one authority. It has no import of Node.

import type { InspectOptionsStylized } from "node:util";
import { argumentError } from "../adaptor/errors.mjs";
import { FixtureDevice } from "../adaptor/fixture.mjs";
import { inspect, made, onlyLibrary, optionsOf } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import { Exchange } from "./exchange.mjs";
import type { ExchangeLike, RestSender } from "./exchange.mjs";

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

/** What a connection is, for the native module. */
type Spec =
  | { readonly kind: "https"; readonly authority: string; readonly account: string; readonly verifyTls: boolean;
      readonly caFile: string | null; readonly caPem: string | null }
  | { readonly kind: "ssh"; readonly authority: string; readonly account: string; readonly knownHosts: string }
  | { readonly kind: "shellOverRest" | "asmShell"; readonly inner: Connection }
  | { readonly kind: "account"; readonly inner: Connection; readonly account: string }
  | { readonly kind: "file"; readonly path: string }
  | { readonly kind: "bytes"; readonly name: string; readonly content: Uint8Array }
  | { readonly kind: "fixture"; readonly device: FixtureDevice }
  | { readonly kind: "exchange"; readonly send: RestSender; readonly verifiesTls: boolean };

function text(value: string, what: string): string {
  if (typeof value !== "string") throw argumentError(`${what} is a string`);
  return value;
}

export let specOf: (connection: Connection) => Spec;

/**
 * The transport to one authority. It holds no password: at each login the driver asks the `credentials` function of
 * the options. A driver takes a connection.
 *
 * @example
 * ```ts
 * const https = Connection.https("bigip.example:443", "admin");
 * const drivers = [new RestDriver(https), new TmshDriver(Connection.shellOverRest(https))];
 * await using adaptor = await Adaptor.open({ "east-a": drivers }, {
 *   credentials: (authority, account) => vault.password(authority, account),
 * });
 * ```
 */
export class Connection {
  readonly #spec: Spec;

  static { specOf = connection => connection.#spec; }

  protected constructor();
  /** @internal */
  protected constructor(token: typeof made, spec: Spec);
  protected constructor(token?: typeof made, spec?: Spec) {
    onlyLibrary(token, "use Connection.https, ssh, shellOverRest, asmShell, file, bytes, fixture or exchange");
    this.#spec = Object.freeze(spec as Spec);
    Object.freeze(this);
  }

  /**
   * HTTPS to a management authority, such as `bigip.example:443`, for one account. The certificate of the device must
   * come from a public certificate authority, or from those in the options.
   */
  static https(authority: string, account: string, options?: HttpsOptions): Connection {
    const { verifyTls = true, caFile, caPem } = optionsOf(options, ["verifyTls", "caFile", "caPem"]);
    return new this(made, {
      kind: "https", authority: text(authority, "an authority"), account: text(account, "an account"),
      verifyTls: verifyTls !== false,
      caFile: caFile === undefined ? null : text(caFile, "a certificate authority file"),
      caPem: caPem === undefined ? null : text(caPem, "PEM text"),
    });
  }

  /**
   * SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with an OpenSSH
   * known-hosts file. The first connection to a new host records its key; a changed key fails.
   */
  static ssh(authority: string, account: string, knownHosts: string): Connection {
    return new this(made, {
      kind: "ssh", authority: text(authority, "an authority"), account: text(account, "an account"),
      knownHosts: text(knownHosts, "a known-hosts file"),
    });
  }

  /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
  static shellOverRest(https: Connection): Connection {
    if (!(https instanceof Connection)) throw argumentError("Connection.shellOverRest takes a Connection");
    return new this(made, { kind: "shellOverRest", inner: https });
  }

  /** The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option of a `TmshDriver`. */
  static asmShell(shell: Connection): Connection {
    if (!(shell instanceof Connection)) throw argumentError("Connection.asmShell takes a Connection");
    return new this(made, { kind: "asmShell", inner: shell });
  }

  /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
  static file(path: string): Connection { return new this(made, { kind: "file", path: text(path, "a path") }); }

  /** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
  static bytes(name: string, content: Uint8Array): Connection {
    if (!(content instanceof Uint8Array)) throw argumentError("the content of a connection is a Uint8Array");
    return new this(made, { kind: "bytes", name: text(name, "a name"), content: content.slice() });
  }

  /** The fixture device, for tests: iControl REST and tmsh. */
  static fixture(device: FixtureDevice): Connection {
    if (!(device instanceof FixtureDevice)) throw argumentError("Connection.fixture takes a FixtureDevice");
    return new this(made, { kind: "fixture", device });
  }

  /**
   * iControl REST through your exchange, which adds the credentials itself: an `Exchange`, an object with
   * `send(request)` and `verifiesTls`, or a function that sends one request. It runs in this process.
   */
  static exchange(exchange: ExchangeLike | RestSender): Connection {
    if (typeof exchange === "function") return new this(made, { kind: "exchange", send: exchange, verifiesTls: false });
    if (typeof exchange?.send !== "function") throw argumentError("an exchange has send(request), or is a function");
    return new this(made, { kind: "exchange", send: Exchange.sender(exchange), verifiesTls: exchange.verifiesTls === true });
  }

  /**
   * A copy of the connection for another account. A driver reads the roles of the account at the first qualify, and
   * refuses what they do not permit. HTTPS and SSH log in as it.
   */
  withAccount(account: string): Connection {
    const inner = this.#spec.kind === "account" ? this.#spec.inner : this;
    return new (this.constructor as typeof Connection)(made, {
      kind: "account", inner, account: text(account, "an account"),
    });
  }

  /** The kind of the transport. */
  get kind(): ConnectionKind { return this.#spec.kind === "account" ? this.#spec.inner.kind : this.#spec.kind; }

  /** The authority of an HTTPS or SSH connection, or of the connection under it, or null. */
  get authority(): string | null {
    const spec = this.#spec;
    if ("inner" in spec) return spec.inner.authority;
    return "authority" in spec ? spec.authority : null;
  }

  /** The account, or null. */
  get account(): string | null {
    const spec = this.#spec;
    if ("account" in spec) return spec.account;
    return "inner" in spec ? spec.inner.account : null;
  }

  toJSON(): { kind: ConnectionKind; authority: string | null; account: string | null } {
    return { kind: this.kind, authority: this.authority, account: this.account };
  }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized, show: Inspect): string {
    return `Connection ${show(this.toJSON(), options)}`;
  }
}
