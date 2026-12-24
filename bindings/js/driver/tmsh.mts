// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The commands and the queries of tmsh, and the writer.

import { waitSteps } from "../adaptor/call.mjs";
import type { Steps } from "../adaptor/call.mjs";
import { waitDriver } from "../adaptor/drivers.mjs";
import type { DriverSettings } from "../adaptor/drivers.mjs";
import { argumentError, notSent, rangeError } from "../adaptor/errors.mjs";
import { made, onlyLibrary, optionsOf } from "../internal.mjs";
import type { Folder, ObjectPath } from "../model/index.mjs";
import { SecretToken, resolving } from "../secret/secret.mjs";
import type { SecretValue } from "../secret/secret.mjs";
import type { ConnectedDriver } from "../transport/options.mjs";

/**
 * Part of a tmsh request after the component and the name. A string is one name, option or value, and the library adds
 * the necessary quotes. An array is a list or a group of settings, which tmsh has in braces. A `SecretToken` is the
 * place for a secret, after an option such as `password`. Only SSH permits it.
 */
export type TmshArgument = string | SecretToken | readonly TmshArgument[];

/** Read of one component. Without a name and a pattern, it reads the objects in all folders. */
export interface TmshQuery {
  /**
   * `list`, which is the default, reads configuration, and all properties if there are no arguments. `show` reads the
   * state or the statistics, with exact numbers. `help` reads the manual page.
   */
  action?: "list" | "show" | "help";
  /** Component, such as `ltm pool`, a module such as `ltm`, or `/` for all modules. */
  component: string;
  /** One object. The library refuses a pattern here. */
  name?: string | ObjectPath;
  /** Objects with a name that agrees, such as `/Common/web*`. */
  pattern?: string;
  /** Objects in one folder and in the folders below it. */
  folder?: string | Folder;
  /** For example the names of properties. */
  arguments?: readonly TmshArgument[];
  /** Leaves out each setting with its default value, as a saved configuration does. */
  withoutDefaults?: boolean;
}

/** Verb of a command. The device decides if a component accepts it. */
export type TmshVerb =
  | "cp" | "create" | "delete" | "generate" | "install" | "load" | "modify" | "mv" | "publish" | "reset-stats"
  | "restart" | "revoke" | "run" | "save" | "send-mail" | "start" | "stop" | "uninstall";

/** Command that can change a device. */
export type TmshCommand =
  | {
    verb: TmshVerb;
    /** Component, such as `ltm pool`. */
    component: string;
    /** One object. The library refuses a name that can select more than one. */
    name?: string | ObjectPath;
    /** Each object of one folder with a name that agrees, such as `/Common/web*`. */
    pattern?: string;
    /** What follows the name. */
    arguments?: readonly TmshArgument[];
  }
  | {
    verb: "reboot" | "shutdown";
    /** For example a slot or a boot volume. */
    arguments?: readonly TmshArgument[];
  }
  | {
    verb: "save-to-file";
    /** `show` query. Its output goes to a new file in `/shared` on the device. */
    query: TmshQuery;
    /** Name of the file, without a folder. */
    file: string;
  };

/** `validate` finds the errors and changes nothing. `apply` makes all the changes or none. */
export type TmshMode = "validate" | "apply";

/** One object in an output. */
export interface TmshEntry {
  /** Text before the brace, such as `ltm pool web`. */
  readonly header: string;
  /** Name with its folder, if the object has one. */
  readonly name: string | null;
  /** Text in the braces. For an iRule, this is its source. */
  readonly body: string;
  /**
   * Names and values in their order, as tmsh writes them. A value that is a list or a group has its braces. The source
   * of an iRule has no settings.
   */
  readonly settings: ReadonlyArray<readonly [name: string, value: string]>;
}

/** Output of a query. */
export interface TmshOutput {
  /** Text as tmsh wrote it, without the warnings. */
  readonly text: string;
  /** Warnings, for example that a component is deprecated. */
  readonly warnings: readonly string[];
  /** Options that the library added and the component accepted. Without `raw`, tmsh can round a number. */
  readonly options: readonly string[];
  /** Objects, or null if the text is a table or other text. */
  readonly entries: readonly TmshEntry[] | null;
}

const queryFields: Readonly<Record<string, string>> = {
  action: "action", component: "component", name: "name", pattern: "pattern", folder: "folder",
  arguments: "arguments", withoutDefaults: "without_defaults",
};
const commandFields: Readonly<Record<string, string>> = {
  verb: "verb", component: "component", name: "name", pattern: "pattern", arguments: "arguments", query: "query",
  file: "file",
};

type Fields = Record<string, unknown>;

/** Without this check, a name that is undefined by mistake would select all the objects. */
function tmshFields(value: object, names: Readonly<Record<string, string>>, type: string): Fields {
  return Object.fromEntries(Object.entries(value).map(([name, field]) => {
    const wire = Object.hasOwn(names, name) ? names[name] : undefined;
    if (wire === undefined) throw argumentError(`a ${type} has no field ${name}`);
    if (field == null) throw argumentError(`the field ${name} of a ${type} has no value`);
    if (name === "arguments") return [name, tmshArguments(field)];
    if (name === "query") return [name, tmshQuery(field)];
    return [wire, typeof field === "object" ? String(field) : field];
  }));
}

function tmshArguments(values: unknown): readonly TmshArgument[] {
  if (!Array.isArray(values)) throw argumentError("the arguments of a tmsh request must be an array");
  return values.map((value: unknown) => {
    if (typeof value === "string" || value instanceof SecretToken) return value;
    if (Array.isArray(value)) return tmshArguments(value);
    throw argumentError("a tmsh argument must be a string, an array or a SecretToken");
  });
}

export const tmshQuery = (query: TmshQuery): Fields => ({ action: "list", ...tmshFields(query, queryFields, "TmshQuery") });

const tmshTokens = (value: TmshArgument): SecretToken[] =>
  (typeof value === "string" ? [] : value instanceof SecretToken ? [value] : value.flatMap(tmshTokens));

/** The options of a writer. */
export interface WriterOptions {
  /**
   * The longest time for one change in milliseconds. The default is 30,000. Over iControl REST, a request also has the
   * limit of its connection.
   */
  limitMs?: number | undefined;
}

/** What runs one raw operation of a driver in the form of the entry: `waitDriver` or `blockDriver`. */
type RunDriver = <T, R>(
  driver: ConnectedDriver, operation: string, input: unknown, options: DriverSettings, finish: (value: T) => R,
) => unknown;

/** The steps of each change, for the writer of the two entries. */
export class WriterSteps {
  readonly #driver: ConnectedDriver;
  readonly #settings: DriverSettings;
  readonly #limitMs: number;
  readonly #over: RunDriver;

  constructor(driver: ConnectedDriver, options: (DriverSettings & WriterOptions) | undefined, over: RunDriver) {
    const { limitMs = 30_000, secrets, credentials } = optionsOf(options, ["limitMs", "secrets", "credentials"]);
    if (!(limitMs > 0 && Number.isFinite(limitMs))) throw rangeError("limitMs must be more than zero");
    this.#driver = driver;
    this.#settings = { secrets, credentials };
    this.#limitMs = limitMs;
    this.#over = over;
  }

  * run(command: TmshCommand): Steps<string> {
    const fields = tmshFields(command, commandFields, "TmshCommand");
    return yield* this.#change({ action: "run", command: fields }, [fields]);
  }

  * transaction(commands: readonly TmshCommand[], mode: TmshMode): Steps<void> {
    const list = commands.map(command => tmshFields(command, commandFields, "TmshCommand"));
    yield* this.#change({ action: "transaction", commands: list, mode }, list);
  }

  * merge(configuration: string, mode: TmshMode): Steps<void> {
    yield* this.#change({ action: "merge", configuration, mode }, []);
  }

  * edit(
    component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string | PromiseLike<string>,
  ): Steps<boolean> {
    let current: string;
    try {
      const query = tmshQuery({ component, name, withoutDefaults: true });
      current = yield this.#over(this.#driver, "tmsh_read", { query }, this.#settings, (output: TmshOutput) => output.text);
    } catch (error) {
      throw notSent(error);
    }
    const text: string = yield edit(current);
    if (text === current) return false;
    yield* this.merge(text, mode);
    return true;
  }

  * #change(change: Fields, commands: readonly Fields[]): Steps<string> {
    const tokens = new Map(commands.flatMap(command => tmshTokens((command.arguments ?? []) as TmshArgument))
      .map(token => [JSON.stringify(token), token]));
    const values: SecretValue[] = [];
    try {
      const secrets = [];
      for (const token of tokens.values()) {
        const value = yield* resolving(this.#settings.secrets, token);
        values.push(value);
        secrets.push({ token, value: value.reveal() });
      }
      const input = { change, limit_seconds: this.#limitMs / 1000, secrets };
      return yield this.#over(this.#driver, "tmsh_change", input, this.#settings,
        (result: { output: string }) => result.output);
    } finally {
      for (const value of values) value.clear();
    }
  }
}

export let writerOf: (driver: ConnectedDriver, options: (DriverSettings & WriterOptions) | undefined) => TmshWriter;

/**
 * Changes a device through tmsh. `TmshDriver.writer` makes it. Each method sends its change one time. It does not read the objects before or after,
 * and it does not save the configuration. To save it, run `{ verb: "save", component: "sys config" }`.
 *
 * Each method rejects with a `BigipError` if the change is not valid, a secret is not available, or the device did not
 * confirm the change. Its `delivery` says how far the change came. `not-sent`: the device did not get it.
 * `maybe-delivered`: the result is not known, so read the objects before you send another change. `answered`: the
 * device refused it.
 *
 * @example
 * ```ts
 * const writer = driver.writer({ credentials });
 * const change: TmshCommand = { verb: "modify", component: "ltm pool", name: "/Common/web",
 *   arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]] };
 * await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
 * await writer.run(change);
 * ```
 */
export class TmshWriter {
  readonly #steps: WriterSteps;

  static { writerOf = (driver, options) => new TmshWriter(made, driver, options); }

  private constructor(
    token: typeof made, driver: ConnectedDriver, options: (DriverSettings & WriterOptions) | undefined,
  ) {
    onlyLibrary(token, "use driver.writer(options)");
    this.#steps = new WriterSteps(driver, options, waitDriver);
    Object.freeze(this);
  }

  /** Run one command, and give the text that tmsh wrote. */
  async run(command: TmshCommand): Promise<string> { return waitSteps(this.#steps.run(command)); }

  /** Run commands in one transaction. Each one must create, modify or delete one object. */
  async transaction(commands: readonly TmshCommand[], mode: TmshMode): Promise<void> {
    return waitSteps(this.#steps.transaction(commands, mode));
  }

  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   */
  async merge(configuration: string, mode: TmshMode): Promise<void> {
    return waitSteps(this.#steps.merge(configuration, mode));
  }

  /**
   * Change the text of one object, as the `edit` command of tmsh does. If the text is the same, this gives false, and
   * the device gets no change. A merge does not remove a member of a list. Another user can change the object between
   * the read and the merge.
   *
   * @param edit Gets the text without the default values, and gives the new text.
   */
  async edit(
    component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string | PromiseLike<string>,
  ): Promise<boolean> {
    return waitSteps(this.#steps.edit(component, name, mode, edit));
  }
}
