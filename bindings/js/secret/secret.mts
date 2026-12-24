// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// <reference lib="esnext.disposable" preserve="true" />

// The secrets: tokens, values, resolvers and the map of an agent. It has no import of Node.

import { offline, waitSteps } from "../adaptor/call.mjs";
import type { Steps } from "../adaptor/call.mjs";
import { argumentError, isBigipError, makeError } from "../adaptor/errors.mjs";
import type { AnyBigipError } from "../adaptor/errors.mjs";
import { FixedMap, frozen, made, onlyLibrary, optionsOf } from "../internal.mjs";

type Reason = "no-resolver" | "not-found" | "not-allowed" | "resolver-failed" | "invalid-value";

const secretClasses: Readonly<Record<string, string>> = {
  "no-resolver": "missing-input", "not-found": "missing-input", "not-allowed": "denied",
  "resolver-failed": "unavailable",
};

/**
 * The error of a secret that is not available, as the core gives it: `not-found` is a `MissingInputError` with the
 * code `bigip.secret.not-found`. The message never has the value.
 */
function secretError(reason: Reason, message: string, options?: ErrorOptions): AnyBigipError {
  return makeError({ class: secretClasses[reason] ?? "invalid", code: `bigip.secret.${reason}`, message }, options);
}

/** True for an error of a secret. */
const isSecretError = (error: unknown): boolean => isBigipError(error) && error.code.startsWith("bigip.secret.");

/** Says which secret a field uses. Use it in a manifest or a declaration in place of the value. */
export class SecretToken {
  readonly secret: string;
  readonly source: string | null;
  readonly version: string | null;

  /**
   * @param secret Name of the secret. If there is a source, it is a location in that source, such as
   * `kv/shop/probe#password`, or the ARN of a secret in AWS.
   * @param options Source with the location, and the version. Without a version, the source selects it.
   */
  constructor(secret: string, options?: { source?: string | null | undefined; version?: string | null | undefined }) {
    const { source = null, version = null } = optionsOf(options, ["source", "version"]);
    if (typeof secret !== "string") throw argumentError("the name of a secret is a string");
    if ([source, version].some(text => text !== null && typeof text !== "string")) {
      throw argumentError("the source and the version of a secret are strings");
    }
    this.secret = secret;
    this.source = source;
    this.version = version;
    Object.freeze(this);
  }

  /** The token as text for a person. */
  toString(): string {
    const { secret, source, version } = this;
    return `${secret}${source === null ? "" : ` in ${source}`}${version === null ? "" : ` version ${version}`}`;
  }

  /** The form in a plan. */
  toJSON(): { secret: string; source?: string; version?: string } {
    const { secret, source, version } = this;
    return { secret, ...(source !== null && { source }), ...(version !== null && { version }) };
  }
}

/**
 * What a resolver needs to get one secret. Without a secret map, `location` is the text of the token, and `kind`,
 * `settings` and `application` are empty.
 */
export interface SecretLookup {
  /** Where the secret is, such as its path in a store or its name. */
  readonly location: string;
  /** Name of the source in the token or in the map, or empty text. */
  readonly source: string;
  /** Version to get, or null if the store selects it. */
  readonly version: string | null;
  /** Kind of the source in the map, such as `vault`. */
  readonly kind: string;
  /** Other fields of the source, such as its address and role. */
  readonly settings: Readonly<Record<string, string>>;
  /** Application that uses the secret. */
  readonly application: string;
}

/** Fields of a secret map. The other fields of a source are its settings. */
export interface SecretMapFields {
  sources?: Record<string, {
    kind: string;
    allow?: Array<{ application: string; locations: string[] }>;
    [setting: string]: string | number | boolean | Array<{ application: string; locations: string[] }> | undefined;
  }>;
  secrets?: Record<string, { source: string; secret: string; version?: string }>;
}

interface MapFields {
  readonly sources: Record<string, { kind: string }>;
  readonly secrets: Record<string, { source: string; secret: string; version?: string }>;
}

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on the agent. It
 * has no secret value. `SecretMap.parse` makes one.
 */
export class SecretMap {
  readonly #fields: MapFields;
  /** Kind of each source, by the name of the source. */
  readonly sources: ReadonlyMap<string, string>;
  /** Names that a token can use without a source. */
  readonly names: readonly string[];

  /**
   * Read the secret map of an agent from TOML text, or from an object with the same fields. No I/O. An error does not
   * repeat the text, because the text can have a secret in the wrong place.
   */
  static parse(source: string | SecretMapFields): SecretMap { return new SecretMap(made, offline("secret_map", source)); }

  private constructor(token: typeof made, fields: MapFields) {
    onlyLibrary(token, "use SecretMap.parse(source)");
    this.#fields = fields;
    this.sources = new FixedMap(Object.entries(fields.sources).map(([name, { kind }]) => [name, kind]));
    this.names = Object.freeze(Object.keys(fields.secrets));
    Object.freeze(this);
  }

  /**
   * Find the source and the location of a token. This does not connect to the source.
   * @throws a `BigipError` with a code `bigip.secret.…` if the map does not permit the lookup.
   */
  lookup(application: string, token: SecretToken): SecretLookup {
    if (!(token instanceof SecretToken)) throw argumentError("expected a SecretToken");
    const [found] = offline<readonly { lookup: SecretLookup; refusal?: { reason: string; message: string } }[]>(
      "secret_lookup", { map: this, application, tokens: [token] });
    if (found === undefined) throw secretError("not-found", `the secret map does not have ${token}`);
    const { lookup, refusal } = found;
    if (refusal !== undefined) throw secretError(refusal.reason.replaceAll("_", "-") as Reason, refusal.message);
    return frozen(lookup);
  }

  /** The fields of the map. */
  toJSON(): SecretMapFields { return this.#fields; }
}

/**
 * Value of one secret. `JSON.stringify` refuses it, and no text form shows it. JavaScript cannot overwrite a string,
 * so each copy that is text stays in memory until the garbage collector removes it.
 */
export class SecretValue implements Disposable {
  #data: Uint8Array;

  /** The value uses an array without a copy. */
  constructor(secret: string | Uint8Array) {
    // An encoder replaces a half of a surrogate pair, and the device would then get a different secret.
    if (typeof secret === "string" ? /\p{Surrogate}/u.test(secret) : !(secret instanceof Uint8Array)) {
      throw argumentError("a secret must be text or a Uint8Array");
    }
    this.#data = typeof secret === "string" ? new TextEncoder().encode(secret) : secret;
  }

  /** The secret as text. */
  reveal(): string { return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(this.#data); }

  /** The bytes of the secret. `clear` overwrites this array. */
  revealBytes(): Uint8Array { return this.#data; }

  /** Overwrite the bytes of the secret. A `using` statement does this at the end of its block. */
  clear(): void {
    this.#data.fill(0);
    this.#data = new Uint8Array();
  }

  [Symbol.dispose](): void { this.clear(); }

  toString(): string { return "SecretValue(hidden)"; }
  /** Throws a TypeError, because a secret must not be saved. */
  toJSON(): never { throw argumentError("a SecretValue cannot be saved"); }
}

/**
 * What a resolver returns. Null and undefined mean that it does not have the secret. The library overwrites a
 * `Uint8Array` or a `SecretValue` after its use, so return a new one for each call.
 */
export type FoundSecret = string | Uint8Array | SecretValue | null | undefined;

/** Gets secrets from one place, such as a store or a file. For your store, write a class with this method. */
export interface SecretResolver {
  /**
   * Get one secret. An error means that the resolver cannot answer. The driver calls this one time for each token
   * in a change. Use a time limit for each request to a store.
   */
  resolve(lookup: SecretLookup): FoundSecret | PromiseLike<FoundSecret>;
}

/** Function that does the same as `SecretResolver.resolve`. */
export type SecretResolverFunction = (lookup: SecretLookup) => FoundSecret | PromiseLike<FoundSecret>;

/** Resolver, or a function that does the same. */
export type SecretSource = SecretResolver | SecretResolverFunction;

const callResolver = (resolver: SecretSource, lookup: SecretLookup): FoundSecret | PromiseLike<FoundSecret> =>
  (typeof resolver === "function" ? resolver(lookup) : resolver.resolve(lookup));

/** BIG-IP reads empty text as no password, and `$M$` as a value that it encrypted. */
function isPermitted(value: SecretValue): boolean {
  try {
    const text = value.reveal();
    return text !== "" && !text.startsWith("$M$");
  } catch {
    return false;
  }
}

function* askResolver(resolver: SecretSource, lookup: SecretLookup, token: SecretToken): Steps<SecretValue> {
  let value: SecretValue | null;
  try {
    const found: Exclude<FoundSecret, undefined> = (yield callResolver(resolver, lookup)) ?? null;
    value = found === null || found instanceof SecretValue ? found : new SecretValue(found);
  } catch (cause) {
    // An agent is also a resolver, and its error already says why.
    if (isSecretError(cause)) throw cause;
    throw secretError("resolver-failed", `the secret resolver failed for ${token}`, { cause });
  }
  if (value === null) throw secretError("not-found", `the secret resolver does not have ${token}`);
  if (!isPermitted(value)) {
    value.clear();
    throw secretError("invalid-value", `the value for ${token} is empty, is not text or starts with $M$`);
  }
  return value;
}

/**
 * Get the value of a token. Use this to test a resolver, or if your program sends a
 * secret itself. Call `clear` after you use the value.
 * @throws a `BigipError` with a code `bigip.secret.…` if the resolver does not give a value that is permitted.
 */
export async function resolveSecret(resolver: SecretSource | null, token: SecretToken): Promise<SecretValue> {
  return waitSteps(resolving(resolver, token));
}

/** The steps of `resolveSecret`, for the two entries. */
export function* resolving(resolver: SecretSource | null | undefined, token: SecretToken): Steps<SecretValue> {
  if (!(token instanceof SecretToken)) throw argumentError("expected a SecretToken");
  if (resolver == null) throw secretError("no-resolver", `${token} needs a secret resolver: give one as secrets`);
  const { secret: location, source, version } = token;
  return yield* askResolver(resolver,
    frozen({ location, source: source ?? "", version, kind: "", settings: {}, application: "" }), token);
}

/**
 * Ask other resolvers in order, and return the first value. This asks the next resolver only if one does not have
 * the secret. A resolver that fails stops the search, because the next one can have an old value.
 */
export class ChainSecretResolver implements SecretResolver {
  readonly #resolvers: readonly SecretSource[];

  constructor(...resolvers: SecretSource[]) { this.#resolvers = resolvers; }

  async resolve(lookup: SecretLookup): Promise<FoundSecret> {
    for (const resolver of this.#resolvers) {
      const found = (await callResolver(resolver, lookup)) ?? null;
      if (found !== null) return found;
    }
    return null;
  }
}

/**
 * Secret map with a resolver for each kind of source. Use it in an agent that serves more than one application.
 *
 * @example
 * ```ts
 * const agent = new SecretAgent(SecretMap.parse(readFileSync("agent.toml", "utf8")), {
 *   vault: ({ settings, location }) => readVault(settings.address, location),
 * });
 * await agent.check("checkout", new SecretToken("checkout-probe")); // before the first write
 * const adaptor = await Adaptor.open(drivers, { secrets: agent.forApplication("checkout") });
 * ```
 */
export class SecretAgent {
  readonly #resolvers: ReadonlyMap<string, SecretSource>;
  readonly map: SecretMap;

  /** `resolvers` has the resolver for each kind of source, such as `vault`. */
  constructor(map: SecretMap, resolvers: Readonly<Record<string, SecretSource>>) {
    this.map = map;
    this.#resolvers = new Map(Object.entries(resolvers));
  }

  /**
   * Resolver of one application, for `secrets`. If the source does not have the secret, it gives null,
   * so that a `ChainSecretResolver` asks the next resolver. Each other failure stops the chain.
   */
  forApplication(application: string): SecretResolverFunction {
    return async ({ location, source, version }) => {
      try {
        return await this.get(application, new SecretToken(location, { source: source || null, version }));
      } catch (error) {
        if (isBigipError(error) && error.code === "bigip.secret.not-found") return null;
        throw error;
      }
    };
  }

  /**
   * Make sure that the agent can supply a secret now. This gets the value and discards it, because only a read
   * shows that the source gives the secret.
   * @throws a `BigipError` with a code `bigip.secret.…` if the agent cannot supply the secret.
   */
  async check(application: string, token: SecretToken): Promise<void> { (await this.get(application, token)).clear(); }

  /**
   * Get the value of a secret. A driver that has a resolver from `forApplication` calls this itself. Call `clear`
   * after you use the value.
   * @throws a `BigipError` with a code `bigip.secret.…` if the agent cannot supply the secret.
   */
  async get(application: string, token: SecretToken): Promise<SecretValue> {
    const lookup = this.map.lookup(application, token);
    const resolver = this.#resolvers.get(lookup.kind);
    if (resolver === undefined) {
      throw secretError("no-resolver", `${token} needs a secret resolver for the kind ${lookup.kind}`);
    }
    return waitSteps(askResolver(resolver, lookup, token));
  }
}
