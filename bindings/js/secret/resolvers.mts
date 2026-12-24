// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The resolvers of Node.js: the environment, files and the arguments of the program.

import { readFile } from "node:fs/promises";
import { argumentError } from "../adaptor/errors.mjs";
import type { SecretLookup, SecretResolver } from "./secret.mjs";

function refuseVersion({ version }: SecretLookup): void {
  // To ignore the version would write a different value without a message.
  if (version != null) throw argumentError("this resolver has no versions");
}

function variableName(prefix: string, location: string): string {
  // With the `u` flag, a surrogate pair is one character, as in the other languages.
  return prefix + location.replace(/[^A-Za-z0-9]/gu, "_").toUpperCase();
}

/**
 * Gets secrets from the environment variables of the program. The secret `checkout-probe` is in `CHECKOUT_PROBE`,
 * and `kv/shop/api#key` is in `KV_SHOP_API_KEY`.
 */
export class EnvSecretResolver implements SecretResolver {
  readonly prefix: string;

  /**
   * @param prefix Text in front of each name, such as `SHOP_`. Use one if a person that you do not trust can write
   * the tokens.
   */
  constructor(prefix = "") { this.prefix = prefix; }

  resolve(lookup: SecretLookup): string | undefined {
    refuseVersion(lookup);
    const value = process.env[variableName(this.prefix, lookup.location)];
    // Node.js puts this character in place of bytes that are not text.
    if (value?.includes("\ufffd")) throw argumentError("the variable is not text");
    return value;
  }
}

type Pair = readonly [name: string, value: string | undefined];

// `trim` and `\s` use a different set of spaces from the other languages.
const trimEnd = (text: string): string => text.replace(/\p{White_Space}+$/u, "");
const trim = (text: string): string => trimEnd(text).replace(/^\p{White_Space}+/u, "");

/** Name and value at the first `=`. The name is empty if there is no `=`. */
function splitLine(line: string): readonly [string, string] {
  const equals = Math.max(line.indexOf("="), 0);
  return [trimEnd(line.slice(0, equals)), trim(line.slice(equals + 1))];
}

const dotEnvEscapes: Readonly<Record<string, string>> = { n: "\n", r: "\r", t: "\t", '"': '"', "\\": "\\", $: "$" };

/** The value is undefined if its quotes are not correct. */
function splitDotEnvLine(line: string): Pair {
  const [name, text] = splitLine(line.startsWith("export ") ? line.slice("export ".length) : line);
  if (text.startsWith("'")) return [name, /^'([^']*)'\p{White_Space}*(?:#.*)?$/su.exec(text)?.[1]];
  if (text.startsWith('"')) {
    return [name, /^"((?:[^"\\]|\\.)*)"\p{White_Space}*(?:#.*)?$/su.exec(text)?.[1]
      ?.replace(/\\(.)/gsu, (escape, character: string) => dotEnvEscapes[character] ?? escape)];
  }
  return [name, trimEnd(text.replace(/(?:^|\p{White_Space})#.*$/su, ""))];
}

/** Last value for a name. Each line must be correct, so that a mistake in the file does not become "not found". */
async function findInFile(path: string | URL, wanted: string, split: (line: string) => Pair): Promise<string | null> {
  const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await readFile(path));
  let found: string | null = null;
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
export class DotEnvSecretResolver implements SecretResolver {
  readonly path: string | URL;
  readonly prefix: string;

  /**
   * @param path Path of the file. The default is `.env` in the current directory.
   * @param prefix Text in front of each name, as for `EnvSecretResolver`.
   */
  constructor(path: string | URL = ".env", prefix = "") {
    this.path = path;
    this.prefix = prefix;
  }

  async resolve(lookup: SecretLookup): Promise<string | null> {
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
export class KeyValueSecretResolver implements SecretResolver {
  readonly path: string | URL;

  constructor(path: string | URL) { this.path = path; }

  async resolve(lookup: SecretLookup): Promise<string | null> {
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
export class ArgumentSecretResolver implements SecretResolver {
  readonly #secrets = new Map<string, string>();

  /**
   * @param args Arguments. The default is the arguments of this program.
   * @throws `TypeError` if an argument after `--secret` is not correct.
   */
  constructor(args: Iterable<string> = process.argv.slice(2)) {
    const rest = [...args].values();
    for (const argument of rest) {
      if (argument === "--") break;
      let pair: string;
      if (argument === "--secret") pair = rest.next().value ?? "";
      else if (argument.startsWith("--secret=")) pair = argument.slice("--secret=".length);
      else continue;
      const equals = pair.indexOf("=");
      if (equals < 1) throw argumentError("an argument after --secret must have the form NAME=VALUE");
      this.#secrets.set(pair.slice(0, equals), pair.slice(equals + 1));
    }
  }

  resolve(lookup: SecretLookup): string | undefined {
    refuseVersion(lookup);
    return this.#secrets.get(lookup.location);
  }
}
