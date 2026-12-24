// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The connection: the transport to one authority. The package exports it through transport/index.mjs and
// sync/index.mjs. It has no import of Node.

import { FixtureDevice } from "../adaptor/fixture.mjs";
import { keyBrand } from "../adaptor/key.mjs";
import { optionsOf, senders } from "../internal.mjs";
import { argumentError } from "../adaptor/errors.mjs";

const inspectSymbol = Symbol.for("nodejs.util.inspect.custom");

function text(value, what) {
  if (typeof value !== "string") throw argumentError(`${what} is a string`);
  return value;
}

function sendOf(mine) {
  if (typeof mine === "function") return [mine, false];
  const send = senders.get(mine) ?? (typeof mine?.send === "function" ? mine.send.bind(mine) : null);
  if (send === null) throw argumentError("an exchange has send(request), or is a function");
  return [send, mine.verifiesTls === true];
}

/**
 * The transport to one authority. It holds no password: at each login the driver asks the `credentials` function of
 * the options. A driver takes a connection: `new RestDriver(Connection.https("bigip.example:443", "admin"))`.
 */
export class Connection {
  #spec;

  constructor(token, spec) {
    if (token !== keyBrand) {
      throw argumentError("use Connection.https, ssh, shellOverRest, asmShell, file, bytes, fixture or exchange");
    }
    this.#spec = spec;
    Object.freeze(this);
  }

  /**
   * HTTPS to a management authority, such as `bigip.example:443`, for one account. `caFile` or `caPem` gives your own
   * certificate authorities, in place of the public ones.
   */
  static https(authority, account, options) {
    const { verifyTls = true, caFile, caPem } = optionsOf(options, ["verifyTls", "caFile", "caPem"]);
    return new Connection(keyBrand, Object.freeze(["https", text(authority, "an authority"),
      text(account, "an account"), verifyTls !== false,
      caFile === undefined ? null : text(caFile, "a certificate authority file"),
      caPem === undefined ? null : text(caPem, "PEM text")]));
  }

  /**
   * SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with an OpenSSH
   * known-hosts file. The first connection to a new host records its key; a changed key fails.
   */
  static ssh(authority, account, knownHosts) {
    return new Connection(keyBrand, Object.freeze(["ssh", text(authority, "an authority"),
      text(account, "an account"), text(knownHosts, "a known-hosts file")]));
  }

  /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
  static shellOverRest(https) {
    if (!(https instanceof Connection)) throw argumentError("Connection.shellOverRest takes a Connection");
    return new Connection(keyBrand, Object.freeze(["shell", https]));
  }

  /** The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option of a `TmshDriver`. */
  static asmShell(shell) {
    if (!(shell instanceof Connection)) throw argumentError("Connection.asmShell takes a Connection");
    return new Connection(keyBrand, Object.freeze(["asm", shell]));
  }

  /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
  static file(path) { return new Connection(keyBrand, Object.freeze(["file", text(path, "a path")])); }

  /** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
  static bytes(name, content) {
    if (!(content instanceof Uint8Array)) throw argumentError("the content of a connection is a Uint8Array");
    return new Connection(keyBrand, Object.freeze(["bytes", text(name, "a name"), content.slice()]));
  }

  /** The fixture device, for tests: iControl REST and tmsh. */
  static fixture(device) {
    if (!(device instanceof FixtureDevice)) throw argumentError("Connection.fixture takes a FixtureDevice");
    return new Connection(keyBrand, Object.freeze(["fixture", device]));
  }

  /**
   * iControl REST through your exchange, which adds the credentials itself: an `Exchange`, an object with
   * `send(request)` and `verifiesTls`, or a function that sends one request. It runs in this process.
   */
  static exchange(mine) {
    const [send, verifiesTls] = sendOf(mine);
    return new Connection(keyBrand, Object.freeze(["exchange", send, verifiesTls]));
  }

  /**
   * A copy of the connection for another account. A driver reads the roles of the account at the first qualify, and
   * refuses what they do not permit. HTTPS and SSH log in as it.
   */
  withAccount(account) {
    const inner = this.#spec[0] === "account" ? this.#spec[1] : this;
    return new Connection(keyBrand, Object.freeze(["account", inner, text(account, "an account")]));
  }

  /** The kind: `https`, `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture` or `exchange`. */
  get kind() {
    const [kind, inner] = this.#spec;
    if (kind === "account") return inner.kind;
    return { shell: "shellOverRest", asm: "asmShell" }[kind] ?? kind;
  }

  /** The authority of an HTTPS or SSH connection, or of the connection under it, or null. */
  get authority() {
    const [kind, a] = this.#spec;
    if (kind === "https" || kind === "ssh") return a;
    if (kind === "shell" || kind === "asm" || kind === "account") return a.authority;
    return null;
  }

  /** The account, or null. */
  get account() {
    const [kind, a, b] = this.#spec;
    if (kind === "https" || kind === "ssh" || kind === "account") return b;
    if (kind === "shell" || kind === "asm") return a.account;
    return null;
  }

  /** For the native module: `[kind, ...]`. */
  get _spec() { return this.#spec; }

  toJSON() { return { kind: this.kind, authority: this.authority, account: this.account }; }
  [inspectSymbol](depth, options, inspect) { return `Connection ${inspect(this.toJSON(), options)}`; }
}
