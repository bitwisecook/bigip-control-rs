// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { AsyncResource } from "node:async_hooks";
import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";

/** The library rejected an operation. A process or JSON failure is an ordinary Error. */
export class BindingError extends Error {
  /**
   * @param {string} code Machine-readable rejection code.
   * @param {string} message Reason for the rejection.
   * @param {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null} [detail] Fields of the
   * error. Only `secret_write`, `tmsh_change` and the operations on declared applications give them.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(code, message, detail = null, options) {
    super(message, options);
    /**
     * Machine-readable rejection code.
     * @type {string}
     */
    this.code = code;
    /**
     * Fields of the error, or null. Only `secret_write`, `tmsh_change` and the operations on declared
     * applications give them.
     * @type {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null}
     */
    this.detail = detail;
  }
}

/**
 * Run one operation in a new bigip-control-bridge process. The call blocks until the process stops.
 * @example
 * import { invoke } from "./index.mjs";
 * const policy = invoke("monitor_policy", "/Common/tcp");
 * console.log(policy.monitors);
 * @throws {BindingError} The library rejected the operation.
 * @throws {Error} The process failed, or its response is not valid.
 * @param {string} operation Operation name.
 * @param {unknown} input Input of the operation. It must be serialisable as JSON.
 * @param {object} [options] Process settings.
 * @param {string} [options.executable=bigip-control-bridge] Path, or name of a program on PATH.
 * @param {number} [options.timeout] Timeout of the process in milliseconds. By default there is
 * no limit, because each driver has its own.
 * @returns {unknown} Result without its envelope.
 */
export function invoke(operation, input, { executable = "bigip-control-bridge", timeout } = {}) {
  const run = spawnSync(executable, ["binding"], {
    input: JSON.stringify({ version: 1, operation, input }),
    encoding: "utf8",
    timeout,
    maxBuffer: 64 * 1024 * 1024,
  });
  if (run.error) throw run.error;
  if (run.status !== 0) throw new Error(run.stderr.trim() || "bigip-control-bridge binding failed");
  return openEnvelope(run.stdout);
}

/** The cause is the error of a `CustomRestDriver`. */
function openEnvelope(reply, cause) {
  const envelope = JSON.parse(reply);
  if (envelope?.version !== 1 || ("result" in envelope) === ("error" in envelope)) {
    throw new Error("Invalid BIG-IP response envelope");
  }
  if (envelope.error) {
    const { code, message, detail } = envelope.error;
    throw new BindingError(code, message, detail, cause === undefined ? undefined : { cause });
  }
  return envelope.result;
}

export * from "./management.mjs";
import { ManagementClient } from "./management.mjs";

/** One iControl REST request for a `CustomRestDriver`. `console.log` does not show its body. */
export class RestRequest {
  #body;

  constructor(method, target, headers, body) {
    /**
     * @type {string}
     * @readonly
     */
    this.method = method;
    /**
     * Path and query, without the host.
     * @type {string}
     * @readonly
     */
    this.target = target;
    /**
     * Headers, without credentials.
     * @type {Readonly<Record<string, string>>}
     * @readonly
     */
    this.headers = headers;
    this.#body = body;
    Object.freeze(this);
  }

  /**
   * Body, or null for a read. It can contain the value of a secret, so do not log it. The library overwrites this
   * array after the driver gives its answer.
   * @type {Uint8Array|null}
   */
  get body() { return this.#body; }
}

/**
 * Answer of the device, for each status. A `Response` from `fetch` is also an answer.
 * @typedef {object} RestAnswer
 * @property {number} status HTTP status.
 * @property {Iterable<string[]>|Record<string, (string|string[])>} [headers] Headers. A record can have an
 * array for a header that occurs more than one time, as `headers` of `http.IncomingMessage` does.
 * @property {string|Uint8Array|ArrayBuffer|null} [body] Body.
 */

/**
 * Sends one request. It adds the credentials and sends the request one time. Use a time limit for each request.
 * @callback RestSender
 * @param {RestRequest} request Request.
 * @returns {Response|RestAnswer|Promise<Response|RestAnswer>} Answer.
 */

function headerList(headers) {
  const entries = typeof headers[Symbol.iterator] === "function" ? [...headers] : Object.entries(headers);
  const list = entries.flatMap(([name, values]) =>
    [values].flat().filter(value => value !== undefined).flatMap(value => [String(name), String(value)]));
  // A header contains bytes, and each character is one byte.
  if (!list.every(text => /^[\t\x20-\x7e\x80-\xff]*$/.test(text))) throw new TypeError("a header is not correct");
  return list;
}

async function bodyBytes(answer) {
  if (typeof answer.arrayBuffer === "function") return new Uint8Array(await answer.arrayBuffer());
  const { body } = answer;
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (body == null || typeof body === "string") return new TextEncoder().encode(body ?? "");
  throw new TypeError("the body must be text, a Uint8Array or an ArrayBuffer");
}

/** Gives the status, the headers and the body to the native module. */
async function exchange(send, method, target, headers, body) {
  try {
    const answer = await send(new RestRequest(method, target, Object.freeze(Object.fromEntries(headers)), body));
    return [answer.status, headerList(answer.headers ?? {}), await bodyBytes(answer)];
  } finally {
    body?.fill(0);
  }
}

function loadNative() {
  const platform = `${process.platform}-${process.arch}`;
  try {
    return createRequire(import.meta.url)(`./native/${platform}/bigip.node`);
  } catch (cause) {
    throw new Error(`a CustomRestDriver needs the native module of bigip-control for ${platform}. `
      + "See docs/build-bindings.md", { cause });
  }
}

/**
 * A driver that you write, with your own HTTP client. The library makes each `RestRequest`, and decodes and checks
 * each answer. The library operates in this process, and not in a bridge process.
 *
 * Each read of an `Adaptor` with this driver gives a Promise, because your function can be `async`. If your function
 * fails, the result is not known. Its error is `cause` of the `BindingError` or the `SecretError`, and its text is not
 * in their message.
 *
 * Give `verifiesTls: true` if your function verifies the certificate of the appliance. The library sends a secret only
 * through a driver that does, because another host could read it.
 *
 * An `Estate` and `Adaptor.applyDeclared` need a driver of the library.
 * @example
 * const driver = new CustomRestDriver(({ method, target, headers, body }) => fetch(new URL(target, origin), {
 *   method, body, headers: { ...headers, authorization }, redirect: "manual", signal: AbortSignal.timeout(30_000),
 * }), { secrets: new EnvSecretResolver(), verifiesTls: true });
 * const adaptor = createClient().adaptor({ authority: "east", driver });
 * const members = await adaptor.pool("/Common/web").members;
 */
export class CustomRestDriver {
  #native = loadNative();
  #secrets;
  #send;
  #verifiesTls;

  /**
   * @param {RestSender} send Function that sends one request.
   * @param {object} [options] Settings.
   * @param {SecretSource|null} [options.secrets] Resolver for `Adaptor.writeSecret`.
   * @param {boolean} [options.verifiesTls] True if `send` verifies the certificate of the appliance.
   * @throws {Error} If the package has no native module for this platform.
   */
  constructor(send, { secrets = null, verifiesTls = false } = {}) {
    if (typeof send !== "function") throw new TypeError("expected a function that sends a request");
    this.#send = send;
    this.#secrets = secrets;
    this.#verifiesTls = verifiesTls === true;
  }

  /**
   * True if the function verifies the certificate of the appliance. Only then does the library send a secret through it.
   * @type {boolean}
   */
  get verifiesTls() { return this.#verifiesTls; }

  /**
   * Resolver that gets the value of a token. `console.log` does not show it.
   * @type {SecretSource|null}
   */
  get secrets() { return this.#secrets; }

  async _invoke(operation, input) {
    let cause;
    const request = JSON.stringify({ version: 1, operation, input });
    // The driver sees the AsyncLocalStorage of the read.
    const reply = await this.#native.invoke(request, AsyncResource.bind((method, target, headers, body, end) => {
      exchange(this.#send, method, target, headers, body).then(answer => end(...answer)).catch(error => {
        cause = error;
        end();
      });
    }), this.#verifiesTls);
    return openEnvelope(reply, cause);
  }
}

function refuseVersion({ version }) {
  // To ignore the version would write a different value without a message.
  if (version != null) throw new TypeError("this resolver has no versions");
}

function variableName(prefix, location) {
  // With the `u` flag, a surrogate pair is one character, as in the other languages.
  return prefix + location.replace(/[^A-Za-z0-9]/gu, "_").toUpperCase();
}

/**
 * Gets secrets from the environment variables of the program. The secret `checkout-probe` is in `CHECKOUT_PROBE`,
 * and `kv/shop/api#key` is in `KV_SHOP_API_KEY`.
 */
export class EnvSecretResolver {
  /**
   * @param {string} [prefix] Text in front of each name, such as `SHOP_`. Use one if a person that you do not trust
   * can write the tokens.
   */
  constructor(prefix = "") {
    /**
     * @type {string}
     * @readonly
     */
    this.prefix = prefix;
  }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {string|undefined}
   */
  resolve(lookup) {
    refuseVersion(lookup);
    const value = process.env[variableName(this.prefix, lookup.location)];
    // Node.js puts this character in place of bytes that are not text.
    if (value?.includes("�")) throw new TypeError("the variable is not text");
    return value;
  }
}

// `trim` and `\s` use a different set of spaces from the other languages.
const trimEnd = text => text.replace(/\p{White_Space}+$/u, "");
const trim = text => trimEnd(text).replace(/^\p{White_Space}+/u, "");

/** Name and value at the first `=`. The name is empty if there is no `=`. */
function splitLine(line) {
  const equals = Math.max(line.indexOf("="), 0);
  return [trimEnd(line.slice(0, equals)), trim(line.slice(equals + 1))];
}

const dotEnvEscapes = { n: "\n", r: "\r", t: "\t", '"': '"', "\\": "\\", $: "$" };

/** The value is undefined if its quotes are not correct. */
function splitDotEnvLine(line) {
  const [name, text] = splitLine(line.startsWith("export ") ? line.slice("export ".length) : line);
  if (text.startsWith("'")) return [name, /^'([^']*)'\p{White_Space}*(?:#.*)?$/su.exec(text)?.[1]];
  if (text.startsWith('"')) {
    return [name, /^"((?:[^"\\]|\\.)*)"\p{White_Space}*(?:#.*)?$/su.exec(text)?.[1]
      .replace(/\\(.)/gsu, (escape, character) => dotEnvEscapes[character] ?? escape)];
  }
  return [name, trimEnd(text.replace(/(?:^|\p{White_Space})#.*$/su, ""))];
}

/** Last value for a name. Each line must be correct, so that a mistake in the file does not become "not found". */
async function findInFile(path, wanted, split) {
  const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await readFile(path));
  let found = null;
  for (const [index, source] of text.split("\n").entries()) {
    const line = trim(source);
    if (line === "" || line.startsWith("#")) continue;
    const [name, value] = split(line);
    if (name === "" || value === undefined) throw new Error(`line ${index + 1} is not a name, = and a value`);
    if (name === wanted) found = value;
  }
  return found;
}

/**
 * Gets secrets from a `.env` file. The names are the same as for `EnvSecretResolver`. This reads the file for each
 * secret. Make sure that only your account can read it.
 *
 * A line is `NAME=value`, also after `export`. A `#` starts a comment at the start of a line or after a space. Text
 * in `'` is used as it is. Text in `"` can have `\n`, `\r`, `\t`, `\"`, `\\` and `\$`. A `$` has no special
 * meaning, and a value is always on one line. The last line with a name wins.
 */
export class DotEnvSecretResolver {
  /**
   * @param {string|URL} [path] Path of the file. The default is `.env` in the current directory.
   * @param {string} [prefix] Text in front of each name, as for `EnvSecretResolver`.
   */
  constructor(path = ".env", prefix = "") {
    /**
     * @type {string|URL}
     * @readonly
     */
    this.path = path;
    /**
     * @type {string}
     * @readonly
     */
    this.prefix = prefix;
  }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {Promise<string|null>}
   */
  async resolve(lookup) {
    refuseVersion(lookup);
    return findInFile(this.path, variableName(this.prefix, lookup.location), splitDotEnvLine);
  }
}

/**
 * Gets secrets from a file with one `name=value` on each line. The name is the exact text of the token, such as
 * `checkout-probe` or `kv/shop/api#key`. This reads the file for each secret. Make sure that only your account can
 * read it.
 *
 * The value is all the text after the first `=`, without the spaces at its start and end. Quotes have no special
 * meaning. An empty line and a line that starts with `#` have no effect. The last line with a name wins.
 */
export class KeyValueSecretResolver {
  /** @param {string|URL} path Path of the file. */
  constructor(path) {
    /**
     * @type {string|URL}
     * @readonly
     */
    this.path = path;
  }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {Promise<string|null>}
   */
  async resolve(lookup) {
    refuseVersion(lookup);
    return findInFile(this.path, lookup.location, splitLine);
  }
}

/**
 * Gets secrets from the arguments of the program. The argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`,
 * and the name is the exact text of the token. The last argument with a name wins, and `--` ends the arguments that
 * this reads.
 *
 * Other users of the computer can see the arguments of a program, and a shell can keep them in its history. Use this
 * for a test, and a file or a store for other work.
 */
export class ArgumentSecretResolver {
  #secrets = new Map();

  /**
   * @param {Iterable<string>} [args] Arguments. The default is the arguments of this program.
   * @throws {TypeError} If an argument after `--secret` is not correct.
   */
  constructor(args = process.argv.slice(2)) {
    const rest = [...args].values();
    for (const argument of rest) {
      if (argument === "--") break;
      let pair;
      if (argument === "--secret") pair = rest.next().value ?? "";
      else if (argument.startsWith("--secret=")) pair = argument.slice("--secret=".length);
      else continue;
      const equals = pair.indexOf("=");
      if (equals < 1) throw new TypeError("an argument after --secret must have the form NAME=VALUE");
      this.#secrets.set(pair.slice(0, equals), pair.slice(equals + 1));
    }
  }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {string|undefined}
   */
  resolve(lookup) {
    refuseVersion(lookup);
    return this.#secrets.get(lookup.location);
  }
}

/**
 * Create a Node.js client that uses the installed bigip-control-bridge.
 * @param {object} [options] Process settings for each request.
 * @param {string} [options.executable] Path to bigip-control-bridge.
 * @param {number} [options.timeout] Timeout of each process in milliseconds. One read can use more than
 * one request, so it can continue for longer than the timeout of the driver.
 * @returns {ManagementClient} Client that returns native objects.
 */
export function createClient(options) {
  return new ManagementClient((operation, input) => invoke(operation, input, options));
}
