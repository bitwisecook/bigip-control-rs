// SPDX-License-Identifier: MIT

import type { Folder, ObjectPath } from "../model/index.mjs";
import type { SecretToken } from "../secret/index.mjs";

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

/**
 * How far a change came. `not-sent`: the device did not get it. `maybe-delivered`: the result is not known, so read the
 * objects before you send another change. `answered`: the device refused it.
 */
export type TmshDelivery = "not-sent" | "maybe-delivered" | "answered";

/** The device did not confirm a change. The message has no value of a secret. `cause` has the error below this one. */
export class TmshError extends Error {
  constructor(delivery: TmshDelivery, message: string, options?: ErrorOptions);
  readonly delivery: TmshDelivery;
}

/**
 * Changes a device through tmsh. `TmshDriver.writer` makes it. Each method sends its change one time. It does not read the objects before or after,
 * and it does not save the configuration. To save it, run `{ verb: "save", component: "sys config" }`.
 *
 * Each method rejects with a `TmshError` if the change is not valid or the device did not confirm it, and with a
 * `SecretError` if a secret is not available. Then the device did not get the change.
 *
 * @example
 * ```ts
 * const writer = driver.writer({ providers });
 * const change: TmshCommand = { verb: "modify", component: "ltm pool", name: "/Common/web",
 *   arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]] };
 * await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
 * await writer.run(change);
 * ```
 */
export class TmshWriter {
  #private;
  private constructor();
  /** Run one command, and give the text that tmsh wrote. */
  run(command: TmshCommand): Promise<string>;
  /** Run commands in one transaction. Each one must create, modify or delete one object. */
  transaction(commands: readonly TmshCommand[], mode: TmshMode): Promise<void>;
  /**
   * Merge configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do not send a secret
   * over iControl REST: the process list of the device shows the text for a short time.
   */
  merge(configuration: string, mode: TmshMode): Promise<void>;
  /**
   * Change the text of one object, as the `edit` command of tmsh does. If the text is the same, this gives false, and
   * the device gets no change. A merge does not remove a member of a list. Another user can change the object between
   * the read and the merge.
   *
   * @param edit Gets the text without the default values, and gives the new text.
   */
  edit(
    component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string | Promise<string>,
  ): Promise<boolean>;
}
