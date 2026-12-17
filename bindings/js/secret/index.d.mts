// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// <reference lib="esnext.disposable" />

/**
 * Why a secret is not available, or why it is not on the device.
 *
 * - `no_resolver`: the driver has no resolver, or the agent has none for the kind of the source.
 * - `not_found`: the resolver does not have the secret.
 * - `resolver_failed`: the resolver failed.
 * - `invalid_value`: the value is empty, is not text or starts with `$M$`.
 * - `unknown_secret`, `unknown_source`: the map has no secret or no source with this name.
 * - `not_allowed`: the map does not permit this application to use this location.
 * - `invalid_location`: the location has an empty, `.` or `..` part.
 * - `invalid_token`: the token has text that is not permitted.
 * - `not_written`: the driver did not send the change, for example because the object does not exist.
 * - `refused`: the device refused the change.
 * - `uncertain`: the device possibly has the value. Read the object before you write again.
 * - `unconfirmed`: the device accepted the value, but the read after the write failed.
 * - `not_encrypted`: the device shows the value as clear text. Replace the secret at its source.
 */
export type SecretReason =
  | "no_resolver" | "not_found" | "resolver_failed" | "invalid_value"
  | "unknown_secret" | "unknown_source" | "not_allowed" | "invalid_location" | "invalid_token"
  | "not_written" | "refused" | "uncertain" | "unconfirmed" | "not_encrypted";

/**
 * How the device shows a field after the write. `not_shown` means that the device accepted the change, but does not
 * show the field. REST also ignores a field that the object does not have, so examine the name of the field.
 */
export type SecretState = "encrypted" | "not_shown";

/**
 * A secret is not available, or is not on the device. The message never has the value.
 *
 * If a resolver failed, `cause` has its error. That error can repeat a part of the answer from the store, and
 * `console.error` prints it. Thus write only `reason` and `message` to a log.
 */
export class SecretError extends Error {
  constructor(reason: SecretReason, message: string, options?: ErrorOptions);
  readonly reason: SecretReason;
}

/** Says which secret a field uses. Use it in a manifest or a declaration in place of the value. */
export class SecretToken {
  /**
   * @param secret Name of the secret. If there is a source, it is a location in that source, such as
   * `kv/shop/probe#password`, or the ARN of a secret in AWS.
   * @param options Source with the location, and the version. Without a version, the source selects it.
   */
  constructor(secret: string, options?: { source?: string | null; version?: string | null });
  readonly secret: string;
  readonly source: string | null;
  readonly version: string | null;
  /** The token as text for a person. */
  toString(): string;
  /** The form in a plan. */
  toJSON(): { secret: string; source?: string; version?: string };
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

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on the agent. It
 * has no secret value. Make one with `ManagementClient.secretMap`.
 */
export class SecretMap {
  private constructor();
  /** Kind of each source, by the name of the source. */
  readonly sources: ReadonlyMap<string, string>;
  /** Names that a token can use without a source. */
  readonly names: readonly string[];
  /**
   * Find the source and the location of a token. This does not connect to the source.
   * @throws `SecretError` if the map does not permit the lookup.
   */
  lookup(application: string, token: SecretToken): SecretLookup;
  /** The fields of the map. */
  toJSON(): SecretMapFields;
}

/**
 * Value of one secret. `JSON.stringify` refuses it, and no text form shows it. JavaScript cannot overwrite a string,
 * so each copy that is text stays in memory until the garbage collector removes it.
 */
export class SecretValue implements Disposable {
  /** The value uses an array without a copy. */
  constructor(secret: string | Uint8Array);
  /** The secret as text. */
  reveal(): string;
  /** The bytes of the secret. `clear` overwrites this array. */
  revealBytes(): Uint8Array;
  /** Overwrite the bytes of the secret. A `using` statement does this at the end of its block. */
  clear(): void;
  [Symbol.dispose](): void;
  /** Throws a TypeError, because a secret must not be saved. */
  toJSON(): never;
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
  resolve(lookup: SecretLookup): FoundSecret | Promise<FoundSecret>;
}

/** Function that does the same as `SecretResolver.resolve`. */
export type SecretResolverFunction = (lookup: SecretLookup) => FoundSecret | Promise<FoundSecret>;

/** Resolver, or a function that does the same. */
export type SecretSource = SecretResolver | SecretResolverFunction;

/**
 * Get the value of a token as `Adaptor.writeSecret` does. Use this to test a resolver, or if your program sends a
 * secret itself. Call `clear` after you use the value.
 * @throws `SecretError` if the resolver does not give a value that is permitted.
 */
export function resolveSecret(resolver: SecretSource | null, token: SecretToken): Promise<SecretValue>;

/**
 * Ask other resolvers in order, and return the first value. This asks the next resolver only if one does not have
 * the secret. A resolver that fails stops the search, because the next one can have an old value.
 */
export class ChainSecretResolver implements SecretResolver {
  constructor(...resolvers: SecretSource[]);
  resolve(lookup: SecretLookup): Promise<FoundSecret>;
}

/**
 * Secret map with a resolver for each kind of source. Use it in an agent that serves more than one application.
 *
 * @example
 * ```ts
 * const agent = new SecretAgent(client.secretMap(readFileSync("agent.toml", "utf8")), {
 *   vault: ({ settings, location }) => readVault(settings.address, location),
 * });
 * await agent.check("checkout", new SecretToken("checkout-probe")); // before the first write
 * const driver = new RestDriver({ host, username, password, secrets: agent.forApplication("checkout") });
 * ```
 */
export class SecretAgent {
  /** `resolvers` has the resolver for each kind of source, such as `vault`. */
  constructor(map: SecretMap, resolvers: Record<string, SecretSource>);
  readonly map: SecretMap;
  /**
   * Resolver for the driver that writes for one application. If the source does not have the secret, it gives null,
   * so that a `ChainSecretResolver` asks the next resolver. Each other failure stops the chain.
   */
  forApplication(application: string): SecretResolverFunction;
  /**
   * Make sure that the agent can supply a secret now. This gets the value and discards it, because only a read
   * shows that the source gives the secret.
   * @throws `SecretError` if the agent cannot supply the secret.
   */
  check(application: string, token: SecretToken): Promise<void>;
  /**
   * Get the value of a secret. A driver that has a resolver from `forApplication` calls this itself. Call `clear`
   * after you use the value.
   * @throws `SecretError` if the agent cannot supply the secret.
   */
  get(application: string, token: SecretToken): Promise<SecretValue>;
}

/**
 * Gets secrets from the environment variables of the program. The secret `checkout-probe` is in `CHECKOUT_PROBE`,
 * and `kv/shop/api#key` is in `KV_SHOP_API_KEY`.
 */
export class EnvSecretResolver implements SecretResolver {
  /**
   * @param prefix Text in front of each name, such as `SHOP_`. Use one if a person that you do not trust can write
   * the tokens.
   */
  constructor(prefix?: string);
  readonly prefix: string;
  resolve(lookup: SecretLookup): string | undefined;
}

/**
 * Gets secrets from a `.env` file. The names are the same as for `EnvSecretResolver`. This reads the file for each
 * secret. Make sure that only your account can read it.
 *
 * A line is `NAME=value`, also after `export`. A `#` starts a comment at the start of a line or after a space. Text
 * in `'` is used as it is. Text in `"` can have `\n`, `\r`, `\t`, `\"`, `\\` and `\$`. A `$` has no special
 * meaning, and a value is always on one line. The last line with a name wins.
 */
export class DotEnvSecretResolver implements SecretResolver {
  /**
   * @param path Path of the file. The default is `.env` in the current directory.
   * @param prefix Text in front of each name, as for `EnvSecretResolver`.
   */
  constructor(path?: string | URL, prefix?: string);
  readonly path: string | URL;
  readonly prefix: string;
  resolve(lookup: SecretLookup): Promise<string | null>;
}

/**
 * Gets secrets from a file with one `name=value` on each line. The name is the exact text of the token, such as
 * `checkout-probe` or `kv/shop/api#key`. This reads the file for each secret. Make sure that only your account can
 * read it.
 *
 * The value is all the text after the first `=`, without the spaces at its start and end. Quotes have no special
 * meaning. An empty line and a line that starts with `#` have no effect. The last line with a name wins.
 */
export class KeyValueSecretResolver implements SecretResolver {
  constructor(path: string | URL);
  readonly path: string | URL;
  resolve(lookup: SecretLookup): Promise<string | null>;
}

/**
 * Gets secrets from the arguments of the program. The argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`,
 * and the name is the exact text of the token. The last argument with a name wins, and `--` ends the arguments that
 * this reads.
 *
 * Other users of the computer can see the arguments of a program, and a shell can keep them in its history. Use this
 * for a test, and a file or a store for other work.
 */
export class ArgumentSecretResolver implements SecretResolver {
  /**
   * @param args Arguments. The default is the arguments of this program.
   * @throws `TypeError` if an argument after `--secret` is not correct.
   */
  constructor(args?: Iterable<string>);
  resolve(lookup: SecretLookup): string | undefined;
}
