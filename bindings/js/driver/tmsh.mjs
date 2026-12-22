// SPDX-License-Identifier: MIT

// The tmsh driver. The package exports it through driver/index.mjs.

import { steps } from "../adaptor/call.mjs";
import { overDriver } from "../adaptor/drivers.mjs";
import { isBigipError } from "../adaptor/errors.mjs";
import { frozen, then } from "../internal.mjs";
import { SecretError, SecretToken, resolving } from "../secret/secret.mjs";

/**
 * How far a change came. `NotSent`: the device did not get it. `MaybeDelivered`: the result is not known, so read the
 * objects before you send another change. `Answered`: the device refused it.
 * @typedef {"NotSent"|"MaybeDelivered"|"Answered"} TmshDelivery
 */

/**
 * The device did not confirm a change of a `TmshWriter`. The message has no value of a secret. `cause` has the error
 * below this one.
 */
export class TmshError extends Error {
  /**
   * @param {TmshDelivery} delivery How far the change came.
   * @param {string} message Reason.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(delivery, message, options) {
    super(message, options);
    /**
     * @type {TmshDelivery}
     * @readonly
     */
    this.delivery = delivery;
  }
}

/**
 * Part of a tmsh request after the component and the name. A string is one name, option or value, and the library adds
 * the necessary quotes. An array is a list or a group of settings, which tmsh has in braces. A `SecretToken` is the
 * place for a secret, after an option such as `password`. Only SSH permits it.
 * @typedef {string|SecretToken|TmshArgument[]} TmshArgument
 */

/**
 * Read of one component. Without a name and a pattern, it reads the objects in all folders.
 * @typedef {object} TmshQuery
 * @property {"list"|"show"|"help"} [action] `list`, which is the default, reads configuration, and all properties if
 * there are no arguments. `show` reads the state or the statistics, with exact numbers. `help` reads the manual page.
 * @property {string} component Component, such as `ltm pool`, a module such as `ltm`, or `/` for all modules.
 * @property {string|ObjectPath} [name] One object. The library refuses a pattern here.
 * @property {string} [pattern] Objects with a name that agrees, such as `/Common/web*`.
 * @property {string|Folder} [folder] Objects in one folder and in the folders below it.
 * @property {TmshArgument[]} [arguments] For example the names of properties.
 * @property {boolean} [withoutDefaults] Leaves out each setting with its default value, as a saved configuration does.
 */

/**
 * Command that can change a device. The device decides if a component accepts the verb.
 * @typedef {object} TmshCommand
 * @property {string} verb `cp`, `create`, `delete`, `generate`, `install`, `load`, `modify`, `mv`, `publish`,
 * `reset-stats`, `restart`, `revoke`, `run`, `save`, `send-mail`, `start`, `stop`, `uninstall`, `reboot`, `shutdown`
 * or `save-to-file`. The last three have no component.
 * @property {string} [component] Component, such as `ltm pool`.
 * @property {string|ObjectPath} [name] One object. The library refuses a name that can select more than one.
 * @property {string} [pattern] Each object of one folder with a name that agrees, such as `/Common/web*`.
 * @property {TmshArgument[]} [arguments] What follows the name.
 * @property {TmshQuery} [query] For `save-to-file`, a `show` query. Its output goes to a new file in `/shared`.
 * @property {string} [file] For `save-to-file`, the name of the file, without a folder.
 */

/**
 * One object in an output.
 * @typedef {object} TmshEntry
 * @property {string} header Text before the brace, such as `ltm pool web`.
 * @property {string|null} name Name with its folder, if the object has one.
 * @property {string} body Text in the braces. For an iRule, this is its source.
 * @property {Array<string[]>} settings Names and values in their order, as tmsh writes them. A value that is a
 * list or a group has its braces. The source of an iRule has no settings.
 */

/**
 * Output of a query.
 * @typedef {object} TmshOutput
 * @property {string} text Text as tmsh wrote it, without the warnings.
 * @property {string[]} warnings Warnings, for example that a component is deprecated.
 * @property {string[]} options Options that the library added and the component accepted. Without `raw`, tmsh can
 * round a number.
 * @property {TmshEntry[]|null} entries Objects, or null if the text is a table or other text.
 */

const queryFields = { action: "action", component: "component", name: "name", pattern: "pattern", folder: "folder",
  arguments: "arguments", withoutDefaults: "without_defaults" };
const commandFields = { verb: "verb", component: "component", name: "name", pattern: "pattern",
  arguments: "arguments", query: "query", file: "file" };

/** Without this check, a name that is undefined by mistake would select all the objects. */
function tmshFields(value, names, type) {
  return Object.fromEntries(Object.entries(value).map(([name, field]) => {
    if (!Object.hasOwn(names, name)) throw new TypeError(`a ${type} has no field ${name}`);
    if (field == null) throw new TypeError(`the field ${name} of a ${type} has no value`);
    if (name === "arguments") return [name, tmshArguments(field)];
    if (name === "query") return [name, tmshQuery(field)];
    return [names[name], typeof field === "object" ? String(field) : field];
  }));
}

function tmshArguments(values) {
  if (!Array.isArray(values)) throw new TypeError("the arguments of a tmsh request must be an array");
  return values.map(value => {
    if (typeof value === "string" || value instanceof SecretToken) return value;
    if (Array.isArray(value)) return tmshArguments(value);
    throw new TypeError("a tmsh argument must be a string, an array or a SecretToken");
  });
}

function tmshQuery(query) { return { action: "list", ...tmshFields(query, queryFields, "TmshQuery") }; }

function tmshTokens(values) {
  return values.flatMap(value => Array.isArray(value) ? tmshTokens(value) : value instanceof SecretToken ? [value] : []);
}

const deliveries = { "not-sent": "NotSent", answered: "Answered" };

/** A failure of a change, with the delivery of its record. Without one, the result is not known. */
export function tmshError(error) {
  const delivery = error.detail?.tmsh?.delivery ??
    deliveries[isBigipError(error) ? error.delivery : error.record?.delivery] ?? "MaybeDelivered";
  return new TmshError(delivery, error.message, { cause: error.cause ?? error });
}

/**
 * Changes a device through tmsh. `TmshDriver.writer` makes one.
 *
 * Each method sends its change one time. It does not read the objects before or after, and it does not save the
 * configuration. To save it, run `{ verb: "save", component: "sys config" }`. The resolver of the providers gives the
 * value of each `SecretToken`.
 * @example
 * const writer = driver.writer({ providers });
 * const change = { verb: "modify", component: "ltm pool", name: "/Common/web",
 *   arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]] };
 * await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
 * await writer.run(change);
 */
export class TmshWriter {
  #driver;
  #providers;
  #limitSeconds;
  #sync;

  constructor(driver, { limitSeconds = 30, providers = null } = {}, sync = false) {
    if (!(limitSeconds > 0 && Number.isFinite(limitSeconds))) throw new RangeError("limitSeconds must be more than zero");
    this.#driver = driver;
    this.#providers = providers;
    this.#limitSeconds = limitSeconds;
    this.#sync = sync;
    Object.freeze(this);
  }

  /**
   * Run one command.
   * @param {TmshCommand} command Command.
   * @returns {Promise<string>} Text that tmsh wrote.
   * @throws {TmshError} If the command is not valid, or the device did not confirm it.
   * @throws {SecretError} If a secret is not available. Then the device did not get the change.
   */
  run(command) {
    return steps(this.#sync, this.#run(command));
  }

  /**
   * Run commands in one transaction. Each one must create, modify or delete one object.
   * @param {TmshCommand[]} commands Commands.
   * @param {"validate"|"apply"} mode `validate` finds the errors and changes nothing. `apply` makes all the changes or
   * none.
   * @returns {Promise<void>}
   * @throws {TmshError} If a command is not valid, or the device did not confirm the transaction.
   * @throws {SecretError} If a secret is not available. Then the device did not get the change.
   */
  transaction(commands, mode) { return steps(this.#sync, this.#transaction(commands, mode)); }

  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   * @param {string} configuration Text.
   * @param {"validate"|"apply"} mode As in `transaction`.
   * @returns {Promise<void>}
   * @throws {TmshError} If the device did not confirm the merge.
   */
  merge(configuration, mode) { return steps(this.#sync, this.#merge(configuration, mode)); }

  /**
   * Change the text of one object, as the `edit` command of tmsh does. A merge does not remove a member of a list.
   * Another user can change the object between the read and the merge.
   * @param {string} component Component, such as `ltm pool`.
   * @param {string|ObjectPath} name Object.
   * @param {"validate"|"apply"} mode As in `transaction`.
   * @param {function(string): (string|Promise<string>)} edit Gets the text without the default values, and gives the
   * new text.
   * @returns {Promise<boolean>} False if the text is the same. Then the device gets no change.
   * @throws {TmshError} If the read failed, or the device did not confirm the merge.
   */
  edit(component, name, mode, edit) { return steps(this.#sync, this.#edit(component, name, mode, edit)); }

  * #run(command) {
    const fields = tmshFields(command, commandFields, "TmshCommand");
    return yield* this.#change({ action: "run", command: fields }, [fields]);
  }

  * #transaction(commands, mode) {
    const list = commands.map(command => tmshFields(command, commandFields, "TmshCommand"));
    yield* this.#change({ action: "transaction", commands: list, mode }, list);
  }

  * #merge(configuration, mode) { yield* this.#change({ action: "merge", configuration, mode }, []); }

  * #edit(component, name, mode, edit) {
    let current;
    try {
      current = (yield readTmsh(this.#driver, { component, name, withoutDefaults: true },
        { providers: this.#providers }, this.#sync)).text;
    } catch (error) {
      if (error instanceof TypeError) throw error;
      throw new TmshError("NotSent", error.message, { cause: error });
    }
    const text = yield edit(current);
    if (text === current) return false;
    yield* this.#merge(text, mode);
    return true;
  }

  * #change(change, commands) {
    const tokens = new Map(commands.flatMap(command => tmshTokens(command.arguments ?? []))
      .map(token => [JSON.stringify(token), token]));
    const values = [];
    try {
      const secrets = [];
      for (const token of tokens.values()) {
        const value = yield* resolving(this.#providers?._secrets, token);
        values.push(value);
        secrets.push({ token, value: value.reveal() });
      }
      const input = { change, limit_seconds: this.#limitSeconds, secrets };
      return (yield overDriver(this.#driver, "tmsh_change", input, { providers: this.#providers }, this.#sync)).output;
    } catch (error) {
      throw error instanceof SecretError || error instanceof TypeError ? error : tmshError(error);
    } finally {
      for (const value of values) value.clear();
    }
  }
}

/** Reads one query through a driver, in the form of the entry. */
export function readTmsh(driver, query, options, sync) {
  return then(overDriver(driver, "tmsh_read", { query: tmshQuery(query) }, options, sync), frozen);
}
