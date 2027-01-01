// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { made, onlyLibrary, optionsOf } from "../internal.mjs";
import type { Opened } from "./adaptor.mjs";
import { asyncInSync, block, host, isAsyncFunction, isThenable, native, programFailed, wait } from "./call.mjs";
import type { Start } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import type { AdaptorHandle, KeyTexts, RawKey, SlotHandle } from "./host.mjs";
import { keyFrom, keyOf, keyTexts } from "./key.mjs";
import type { Key } from "./key.mjs";
import type { SyncOptions, WaitOptions } from "./run.mjs";

/** A workload qualified by its naming or registry provider. */
export interface WorkloadId {
  readonly provider: string;
  readonly name: string;
}

/** An object or part qualified by an estate authority. */
export interface AssociationObject {
  readonly authority: string;
  readonly key: Key;
}

/** Select one side of the relationship. */
export type AssociationLookup =
  | { readonly by: "workload"; readonly workload: WorkloadId }
  | { readonly by: "object"; readonly object: AssociationObject };

/** A relationship from one source. An ambiguity marks a candidate. */
export interface WorkloadAssociation {
  readonly workload: WorkloadId;
  readonly object: AssociationObject;
  readonly ambiguity?: string | null;
}

/** Attributed evidence at one revision. A partial source with no rows may lack a revision. */
export interface AssociationSource {
  readonly source: string;
  readonly revision: string | null;
  readonly partialReason?: string | null;
  readonly associations: readonly WorkloadAssociation[];
}

/** Owned evidence for one lookup. The relationships grant no ownership. */
export interface AssociationReport {
  readonly lookup: AssociationLookup;
  readonly sources: readonly AssociationSource[];
}

/** Resolves the exact selector. Honour the signal to interrupt provider I/O. */
export type AssociationResolver =
  (lookup: AssociationLookup, signal?: AbortSignal) =>
    readonly AssociationSource[] | PromiseLike<readonly AssociationSource[]>;

/** Resolver for the synchronous Node entry. */
export type SyncAssociationResolver = (lookup: AssociationLookup) => readonly AssociationSource[];

export type SelectorParts = readonly [string, string | KeyTexts];
type Row<K> = readonly [provider: string, name: string, authority: string, key: K, ambiguity: string | null];
type Source<K> = readonly [source: string, revision: string | null, partialReason: string | null, rows: readonly Row<K>[]];
export type RawAssociationReport = readonly Source<RawKey>[];
export type AssociationInput = readonly Source<KeyTexts>[];

function text(value: unknown): string {
  if (typeof value !== "string" || value.includes("\0")) {
    throw argumentError("expected workload association text without NUL bytes");
  }
  return value;
}

function optional(value: unknown): string | null {
  return value === undefined || value === null ? null : text(value);
}

function safeKey(key: Key): KeyTexts { return keyTexts(keyOf(key)).map(text); }

function inputParts(lookup: AssociationLookup): readonly [number, SelectorParts, AssociationLookup] {
  switch (lookup?.by) {
    case "workload": {
      const provider = text(lookup.workload?.provider);
      const name = text(lookup.workload?.name);
      return [1, [provider, name], Object.freeze({ by: "workload", workload: Object.freeze({ provider, name }) })];
    }
    case "object": {
      const authority = text(lookup.object?.authority);
      const key = keyOf(lookup.object?.key);
      return [2, [authority, safeKey(key)], Object.freeze({ by: "object", object: Object.freeze({ authority, key }) })];
    }
    default:
      throw argumentError("expected a workload or object association selector");
  }
}

function evidenceOf(value: readonly AssociationSource[]): AssociationInput {
  if (!Array.isArray(value)) throw argumentError("expected workload association sources");
  return Array.from(value, (source: AssociationSource): Source<KeyTexts> => {
    if (!Array.isArray(source?.associations)) throw argumentError("expected workload association rows");
    return [text(source.source), optional(source.revision), optional(source.partialReason),
      Array.from(source.associations, (row: WorkloadAssociation): Row<KeyTexts> => [
        text(row?.workload?.provider), text(row?.workload?.name), text(row?.object?.authority),
        safeKey(row?.object?.key), optional(row?.ambiguity),
      ]),
    ];
  });
}

function reportOf(lookup: AssociationLookup, raw: RawAssociationReport): AssociationReport {
  const sources = raw.map(([source, revision, partialReason, rows]) => Object.freeze({
    source, revision, partialReason,
    associations: Object.freeze(rows.map(([provider, name, authority, key, ambiguity]) => Object.freeze({
      workload: Object.freeze({ provider, name }),
      object: Object.freeze({ authority, key: keyFrom(key) }),
      ambiguity,
    }))),
  }));
  return Object.freeze({ lookup, sources: Object.freeze(sources) });
}

function dispatch(
  resolver: AssociationResolver, lookup: AssociationLookup, sync: boolean, signal?: AbortSignal,
): (slot: SlotHandle) => void {
  return (slot): void => {
    const adaptor = native();
    let closed = false;
    const finish = (): void => {
      closed = true;
      signal?.removeEventListener("abort", abort);
    };
    const abort = (): void => {
      finish();
      adaptor.slotFail(slot);
    };
    const fail = (error: unknown): void => {
      if (closed) return;
      finish();
      programFailed(adaptor.slotFail(slot), "bigip.observation.invalid", error);
    };
    const answer = (value: readonly AssociationSource[]): void => {
      if (closed) return;
      const evidence = evidenceOf(value);
      if (closed) return;
      if (adaptor.slotAssociationAnswer(slot, evidence)) finish();
      else fail(argumentError("invalid association evidence"));
    };
    if (signal?.aborted) {
      abort();
      return;
    }
    signal?.addEventListener("abort", abort, { once: true });
    try {
      const value = resolver(lookup, signal);
      if (!isThenable(value)) answer(value);
      else if (sync) {
        Promise.resolve(value).catch(() => {});
        fail(asyncInSync("workload association resolver"));
      } else {
        Promise.resolve(value).then(answer, fail).catch(fail);
      }
    } catch (error) {
      fail(error);
    }
  };
}

function associationCall(
  adaptor: AdaptorHandle, lookup: AssociationLookup, resolver: AssociationResolver, signal?: AbortSignal,
): { lookup: AssociationLookup; start: Start<RawAssociationReport> } {
  if (typeof resolver !== "function") throw argumentError("expected a workload association resolver");
  const [by, parts, selected] = inputParts(lookup);
  return {
    lookup: selected,
    start: (sync, call) => native().adaptorWorkloadAssociations(sync, call, adaptor, by, parts,
      host().bindCallback(dispatch(resolver, selected, sync, signal))),
  };
}

/** A read surface across the authorities of an open adaptor. */
export class ConnectedEstate {
  readonly #open: Opened;

  /** @internal */
  constructor(token: typeof made, adaptor: Opened) {
    onlyLibrary(token, "use adaptor.estate()");
    this.#open = adaptor;
  }

  /** Resolves a workload or object without granting write authority. */
  async workloadAssociations(
    lookup: AssociationLookup, resolver: AssociationResolver, options?: WaitOptions,
  ): Promise<AssociationReport> {
    const { signal } = optionsOf(options, ["signal"]);
    const operation = associationCall(this.#open.handle, lookup, resolver, signal);
    return wait({ signal }, operation.start, raw => reportOf(operation.lookup, raw));
  }
}

/** A read surface across the authorities of the synchronous adaptor. */
export class SyncConnectedEstate {
  readonly #open: Opened;

  /** @internal */
  constructor(token: typeof made, adaptor: Opened) {
    onlyLibrary(token, "use adaptor.estate()");
    this.#open = adaptor;
  }

  /** Resolves a workload or object through a synchronous resolver. */
  workloadAssociations(
    lookup: AssociationLookup, resolver: SyncAssociationResolver, options?: SyncOptions,
  ): AssociationReport {
    if (isAsyncFunction(resolver)) throw asyncInSync("workload association resolver");
    const operation = associationCall(this.#open.handle, lookup, resolver);
    return block(options, operation.start, raw => reportOf(operation.lookup, raw));
  }
}
