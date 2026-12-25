// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The base of each driver: its connection and its options.

import type { InspectOptionsStylized } from "node:util";
import { argumentError } from "../adaptor/errors.mjs";
import { inspect, optionsOf } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { Connection } from "./connection.mjs";

/** Archive formats. */
export type ArchiveFormat = "scf" | "ucs" | "qkview";

/** An option of each driver of a device. */
export interface NameOption {
  /**
   * Another name for the driver, for the source of a field, errors and the journal. The default is `rest`, `tmsh`,
   * `tmctl` or `archive`. Two drivers of a device cannot have the same name. A recovery needs the name that the run had.
   */
  name?: string | undefined;
}

interface Options {
  readonly name?: string | undefined;
  readonly tmui?: TmuiDriver | null | undefined;
  readonly asm?: Connection | null | undefined;
  readonly shell?: Connection | null | undefined;
  readonly format?: ArchiveFormat | null | undefined;
  readonly passphrase?: SecretToken | null | undefined;
}

interface Connected {
  readonly kind: "rest" | "tmsh" | "tmctl" | "archive" | "tmui";
  readonly connection: Connection;
  readonly name: string | null;
  readonly tmui: TmuiDriver | null;
  readonly asm: Connection | null;
  readonly shell: Connection | null;
  readonly format: ArchiveFormat | null;
  readonly passphrase: SecretToken | null;
}

/** The connection and the options of a driver, or undefined for another value. */
export let connectionOf: (driver: unknown) => Connected | undefined;

/** A driver over a connection. */
export abstract class ConnectedDriver {
  readonly #over: Connected;

  static {
    connectionOf = driver => (driver !== null && typeof driver === "object" && #over in driver ? driver.#over : undefined);
  }

  /** @internal */
  protected constructor(kind: Connected["kind"], connection: Connection, options: Options = {}) {
    const { name = null, tmui = null, asm = null, shell = null, format = null, passphrase = null } = options;
    if (!(connection instanceof Connection)) throw argumentError(`a ${new.target.name} takes a Connection`);
    if (name !== null && typeof name !== "string") throw argumentError("the name option is a string");
    if (tmui !== null && !(tmui instanceof TmuiDriver)) throw argumentError("the tmui option is a TmuiDriver");
    if (asm !== null && !(asm instanceof Connection)) throw argumentError("the asm option is a Connection");
    if (shell !== null && !(shell instanceof Connection)) throw argumentError("the shell option is a Connection");
    if (format !== null && typeof format !== "string") throw argumentError("the format option is a string");
    if (passphrase !== null && !(passphrase instanceof SecretToken)) {
      throw argumentError("the passphrase option is a SecretToken");
    }
    this.#over = Object.freeze({ kind, connection, name, tmui, asm, shell, format, passphrase });
  }

  get connection(): Connection { return this.#over.connection; }

  /** The name that the driver has on its device, such as `rest`. */
  get name(): string { return this.#over.name ?? this.#over.kind; }

  /** The kind, the name, the connection and the format, and no secret. */
  toJSON(): Record<string, unknown> {
    const { kind, name, connection, format } = this.#over;
    return { kind, ...(name && { name }), connection: connection.toJSON(), ...(format && { format }) };
  }
  /** @internal */
  [inspect](_: number, options: InspectOptionsStylized, show: Inspect): string {
    return `${this.constructor.name} ${show(this.toJSON(), options)}`;
  }
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a `RestDriver` or a `TmshDriver`. */
export class TmuiDriver extends ConnectedDriver {
  constructor(connection: Connection) { super("tmui", connection); }
}

/** The tmctl statistics driver over a shell connection. */
export class TmctlDriver extends ConnectedDriver {
  constructor(connection: Connection, options?: NameOption) { super("tmctl", connection, optionsOf(options, ["name"])); }
}
