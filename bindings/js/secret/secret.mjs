// SPDX-License-Identifier: MIT

// The parts of the secret layer that do not need Node.js. The package does not export this module.

import { offline, steps } from "../adaptor/call.mjs";
import { frozen, optionsOf } from "../internal.mjs";

/**
 * Why a secret is not available.
 * @typedef {"no_resolver"|"not_found"|"resolver_failed"|"invalid_value"|"unknown_secret"|"unknown_source"|
 * "not_allowed"|"invalid_location"|"invalid_token"} SecretReason
 */

/**
 * A secret is not available. The message never has the value.
 *
 * If a resolver failed, `cause` has its error. That error can repeat a part of the answer from the store, and
 * `console.error` prints it. Thus write only `reason` and `message` to a log.
 */
export class SecretError extends Error {
  /**
   * @param {SecretReason} reason Reason for the failure.
   * @param {string} message Message for a person.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(reason, message, options) {
    super(message, options);
    this.name = "SecretError";
    /**
     * @type {SecretReason}
     * @readonly
     */
    this.reason = reason;
  }
}

/** Says which secret a field uses. Use it in a manifest or a declaration in place of the value. */
export class SecretToken {
  /**
   * @param {string} secret Name of the secret. If there is a source, it is a location in that source, such as
   * `kv/shop/probe#password`, or the ARN of a secret in AWS.
   * @param {object} [options] Source and version.
   * @param {string|null} [options.source] Name of the source with the location.
   * @param {string|null} [options.version] Version. Without one, the source selects it.
   */
  constructor(secret, options) {
    const { source = null, version = null } = optionsOf(options, ["source", "version"]);
    /**
     * @type {string}
     * @readonly
     */
    this.secret = secret;
    /**
     * @type {string|null}
     * @readonly
     */
    this.source = source;
    /**
     * @type {string|null}
     * @readonly
     */
    this.version = version;
    Object.freeze(this);
  }

  /** The token as text for a person. */
  toString() {
    const { secret, source, version } = this;
    return `${secret}${source === null ? "" : ` in ${source}`}${version === null ? "" : ` version ${version}`}`;
  }

  /** The form in a plan. */
  toJSON() {
    return Object.fromEntries(Object.entries(this).filter(([, value]) => value !== null));
  }
}

/**
 * What a resolver needs to get one secret. Without a secret map, `location` is the text of the token, and `kind`,
 * `settings` and `application` are empty.
 * @typedef {object} SecretLookup
 * @property {string} location Where the secret is, such as its path in a store or its name.
 * @property {string} source Name of the source in the token or in the map, or empty text.
 * @property {string|null} version Version to get, or null if the store selects it.
 * @property {string} kind Kind of the source in the map, such as `vault`.
 * @property {Readonly<Record<string, string>>} settings Other fields of the source, such as its address and role.
 * @property {string} application Application that uses the secret.
 */

const parsed = Symbol("parsed");

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on the agent. It
 * has no secret value. `SecretMap.parse` makes one.
 */
export class SecretMap {
  #fields;

  /**
   * Reads the secret map of an agent. No I/O.
   * @param {string|object} source TOML text, or an object with the same fields.
   * @returns {SecretMap}
   * @throws {BindingError} If the map is not correct. The message does not repeat the text, because the text can
   * have a secret in the wrong place.
   */
  static parse(source) { return new SecretMap(parsed, offline("secret_map", source)); }

  constructor(token, fields) {
    if (token !== parsed) throw new TypeError("use SecretMap.parse(source)");
    this.#fields = fields;
    /**
     * Kind of each source, by the name of the source.
     * @type {ReadonlyMap<string, string>}
     * @readonly
     */
    this.sources = new Map(Object.entries(this.#fields.sources).map(([name, { kind }]) => [name, kind]));
    /**
     * Names that a token can use without a source.
     * @type {ReadonlyArray<string>}
     * @readonly
     */
    this.names = Object.freeze(Object.keys(this.#fields.secrets));
    Object.freeze(this);
  }

  /**
   * Find the source and the location of a token. This does not connect to the source.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {SecretLookup}
   * @throws {SecretError} If the map does not permit the lookup.
   */
  lookup(application, token) {
    if (!(token instanceof SecretToken)) throw new TypeError("expected a SecretToken");
    const [{ lookup, refusal }] = offline("secret_lookup", { map: this, application, tokens: [token] });
    if (refusal !== undefined) throw new SecretError(refusal.reason, refusal.message);
    return frozen(lookup);
  }

  /** The fields of the map. */
  toJSON() { return this.#fields; }
}

/**
 * Value of one secret. `JSON.stringify` refuses it, and no text form shows it. JavaScript cannot overwrite a
 * string, so each copy that is text stays in memory until the garbage collector removes it.
 */
export class SecretValue {
  #data;

  /** @param {string|Uint8Array} secret Secret. The value uses an array without a copy. */
  constructor(secret) {
    // An encoder replaces a half of a surrogate pair, and the device would then get a different secret.
    if (typeof secret === "string" ? /\p{Surrogate}/u.test(secret) : !(secret instanceof Uint8Array)) {
      throw new TypeError("a secret must be text or a Uint8Array");
    }
    this.#data = typeof secret === "string" ? new TextEncoder().encode(secret) : secret;
  }

  /** The secret as text. */
  reveal() { return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(this.#data); }

  /**
   * The bytes of the secret. `clear` overwrites this array.
   * @returns {Uint8Array}
   */
  revealBytes() { return this.#data; }

  /** Overwrite the bytes of the secret. A `using` statement does this at the end of its block. */
  clear() {
    this.#data.fill(0);
    this.#data = new Uint8Array();
  }

  [Symbol.dispose ?? Symbol.for("Symbol.dispose")]() { this.clear(); }

  toString() { return "SecretValue(hidden)"; }
  toJSON() { throw new TypeError("a SecretValue cannot be saved"); }
}

/**
 * What a resolver returns. Null and undefined mean that it does not have the secret. The library overwrites a
 * `Uint8Array` or a `SecretValue` after its use, so return a new one for each call.
 * @typedef {string|Uint8Array|SecretValue|null|undefined} FoundSecret
 */

/**
 * Function that does the same as `SecretResolver.resolve`. An error means that it cannot answer. The driver calls
 * it one time for each token in a change. Use a time limit for each request to a store.
 * @callback SecretResolverFunction
 * @param {SecretLookup} lookup Location of the secret.
 * @returns {FoundSecret|Promise<FoundSecret>} Secret.
 */

/**
 * Gets secrets from one place, such as a store or a file. For your store, write a class with this method.
 * @typedef {object} SecretResolver
 * @property {SecretResolverFunction} resolve Gets one secret.
 */

/**
 * Resolver, or a function that does the same.
 * @typedef {SecretResolver|SecretResolverFunction} SecretSource
 */

function callResolver(resolver, lookup) {
  return typeof resolver === "function" ? resolver(lookup) : resolver.resolve(lookup);
}

/** BIG-IP reads empty text as no password, and `$M$` as a value that it encrypted. */
function isPermitted(value) {
  try {
    const text = value.reveal();
    return text !== "" && !text.startsWith("$M$");
  } catch {
    return false;
  }
}

function* askResolver(resolver, lookup, token) {
  let value;
  try {
    const found = (yield callResolver(resolver, lookup)) ?? null;
    value = found === null || found instanceof SecretValue ? found : new SecretValue(found);
  } catch (cause) {
    // An agent is also a resolver, and its error already has a reason.
    if (cause instanceof SecretError) throw cause;
    throw new SecretError("resolver_failed", `the secret resolver failed for ${token}`, { cause });
  }
  if (value === null) throw new SecretError("not_found", `the secret resolver does not have ${token}`);
  if (!isPermitted(value)) {
    value.clear();
    throw new SecretError("invalid_value", `the value for ${token} is empty, is not text or starts with $M$`);
  }
  return value;
}

/**
 * Get the value of a token. Use this to test a resolver, or if your program sends a
 * secret itself. Call `clear` after you use the value.
 * @param {SecretSource|null} resolver Resolver.
 * @param {SecretToken} token Secret.
 * @returns {Promise<SecretValue>}
 * @throws {SecretError} If the resolver does not give a value that is permitted.
 */
export async function resolveSecret(resolver, token) { return steps(false, resolving(resolver, token)); }

/** The steps of `resolveSecret`, for each form. */
export function* resolving(resolver, token) {
  if (!(token instanceof SecretToken)) throw new TypeError("expected a SecretToken");
  if (resolver == null) throw new SecretError("no_resolver", `${token} needs providers with a secret resolver`);
  const { secret: location, source, version } = token;
  return yield* askResolver(resolver,
    frozen({ location, source: source ?? "", version, kind: "", settings: {}, application: "" }), token);
}

/**
 * Ask other resolvers in order, and return the first value. This asks the next resolver only if one does not have
 * the secret. A resolver that fails stops the search, because the next one can have an old value.
 */
export class ChainSecretResolver {
  #resolvers;

  /** @param {...SecretSource} resolvers Resolvers in their order. */
  constructor(...resolvers) { this.#resolvers = resolvers; }

  /**
   * @param {SecretLookup} lookup Location of the secret.
   * @returns {Promise<FoundSecret>}
   */
  async resolve(lookup) {
    for (const resolver of this.#resolvers) {
      const found = (await callResolver(resolver, lookup)) ?? null;
      if (found !== null) return found;
    }
    return null;
  }
}

/**
 * Secret map with a resolver for each kind of source. Use it in an agent that serves more than one application.
 * @example
 * const agent = new SecretAgent(SecretMap.parse(readFileSync("agent.toml", "utf8")), {
 *   vault: ({ settings, location }) => readVault(settings.address, location),
 * });
 * await agent.check("checkout", new SecretToken("checkout-probe")); // before the first write
 * const providers = Providers.inMemory().secrets(agent.forApplication("checkout"));
 */
export class SecretAgent {
  #resolvers;

  /**
   * @param {SecretMap} map Secret map.
   * @param {Record<string, SecretSource>} resolvers Resolver for each kind of source, such as `vault`.
   */
  constructor(map, resolvers) {
    /**
     * @type {SecretMap}
     * @readonly
     */
    this.map = map;
    this.#resolvers = new Map(Object.entries(resolvers));
  }

  /**
   * Resolver for the providers of one application. If the source does not have the secret, it gives null,
   * so that a `ChainSecretResolver` asks the next resolver. Each other failure stops the chain.
   * @param {string} application Application that uses the secrets.
   * @returns {SecretResolverFunction}
   */
  forApplication(application) {
    return async ({ location, source, version }) => {
      try {
        return await this.get(application, new SecretToken(location, { source: source || null, version }));
      } catch (error) {
        if (error instanceof SecretError && error.reason === "not_found") return null;
        throw error;
      }
    };
  }

  /**
   * Make sure that the agent can supply a secret now. This gets the value and discards it, because only a read
   * shows that the source gives the secret.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {Promise<void>}
   * @throws {SecretError} If the agent cannot supply the secret.
   */
  async check(application, token) { (await this.get(application, token)).clear(); }

  /**
   * Get the value of a secret. A driver that has a resolver from `forApplication` calls this itself. Call `clear`
   * after you use the value.
   * @param {string} application Application that uses the secret.
   * @param {SecretToken} token Secret.
   * @returns {Promise<SecretValue>}
   * @throws {SecretError} If the agent cannot supply the secret.
   */
  async get(application, token) {
    const lookup = this.map.lookup(application, token);
    const resolver = this.#resolvers.get(lookup.kind);
    if (resolver === undefined) {
      throw new SecretError("no_resolver", `${token} needs a secret resolver for the kind ${lookup.kind}`);
    }
    return steps(false, askResolver(resolver, lookup, token));
  }
}
