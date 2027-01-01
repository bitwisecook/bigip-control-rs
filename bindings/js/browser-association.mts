// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type {
  AssociationLookup, AssociationObject, AssociationReport, AssociationResolver,
  AssociationSource, WorkloadAssociation, WorkloadId,
} from "./adaptor/association.mjs";
import { argumentError, localError, makeError } from "./adaptor/errors.mjs";
import { keyFrom, keyOf } from "./adaptor/key.mjs";
import type { KeyRecord } from "./adaptor/key.mjs";
import { readFromHost } from "./browser-host.mjs";

type WireKey = Omit<KeyRecord, "name" | "parent"> & { name?: string; parent?: WireKey };
type WireObject = WireKey & { authority: string };
type Selector = { by: "workload"; id: WorkloadId } | { by: "object"; id: WireObject };
type WireSource = {
  source: string;
  revision?: string | undefined;
  coverage: { state: "complete" } | { state: "partial"; reason: string };
  associations: {
    workload: WorkloadId;
    object: WireObject;
    interpretation: { state: "matched" } | { state: "ambiguous"; reason: string };
  }[];
};
type WireReport = { lookup: Selector; observations: WireSource[] };

/** The two association exports of an initialized Wasm module. */
export interface WorkloadAssociationBinding {
  readonly verify: (authorities: string, selector: string, sources: string) => string;
  readonly NativeAssociationIndex: new (authorities: string, sources: string) => {
    lookup(selector: string): string;
    free(): void;
  };
}

let bindings: WorkloadAssociationBinding | undefined;

/** @internal */
export function bindWorkloadAssociations(binding?: WorkloadAssociationBinding): void {
  if (binding !== undefined &&
      (typeof binding?.verify !== "function" || typeof binding?.NativeAssociationIndex !== "function")) {
    throw argumentError("expected the workload association exports of the WebAssembly module");
  }
  bindings = binding && Object.freeze({
    verify: binding.verify,
    NativeAssociationIndex: binding.NativeAssociationIndex,
  });
}

function call<T>(run: () => T): T {
  try {
    return run();
  } catch (error) {
    if (typeof error !== "string") throw error;
    let record;
    try {
      record = JSON.parse(error);
    } catch {
      throw error;
    }
    throw makeError({ record });
  }
}

function text(value: unknown): string {
  if (typeof value !== "string" || value.includes("\0")) {
    throw argumentError("expected workload association text without NUL bytes");
  }
  return value;
}

function object(value: AssociationObject): WireObject {
  return { authority: text(value?.authority), ...keyOf(value?.key).toJSON() };
}

function workload(value: WorkloadId): WorkloadId {
  return { provider: text(value?.provider), name: text(value?.name) };
}

function selector(value: AssociationLookup): string {
  switch (value?.by) {
    case "workload": return JSON.stringify({ by: "workload", id: workload(value.workload) });
    case "object": return JSON.stringify({ by: "object", id: object(value.object) });
    default: throw argumentError("expected a workload or object association selector");
  }
}

function evidence(sources: readonly AssociationSource[]): string {
  if (!Array.isArray(sources)) throw argumentError("expected workload association sources");
  return JSON.stringify(Array.from(sources, (source: AssociationSource): WireSource => {
    if (!Array.isArray(source?.associations)) throw argumentError("expected workload association rows");
    return {
      source: text(source.source),
      revision: source.revision == null ? undefined : text(source.revision),
      coverage: source.partialReason == null
        ? { state: "complete" } : { state: "partial", reason: text(source.partialReason) },
      associations: Array.from(source.associations, (row: WorkloadAssociation) => ({
        workload: workload(row?.workload),
        object: object(row?.object),
        interpretation: row.ambiguity == null
          ? { state: "matched" } : { state: "ambiguous", reason: text(row.ambiguity) },
      })),
    };
  }));
}

function keyRecord(value: WireKey): KeyRecord {
  const key = { kind: value.kind, name: value.name ?? "" };
  return value.parent ? { ...key, parent: keyRecord(value.parent) } : key;
}

function readObject(value: WireObject): AssociationObject {
  return Object.freeze({ authority: value.authority, key: keyFrom(keyRecord(value)) });
}

function report(json: string): AssociationReport {
  const { lookup, observations }: WireReport = JSON.parse(json);
  return Object.freeze({
    lookup: lookup.by === "workload"
      ? Object.freeze({ by: lookup.by, workload: Object.freeze(lookup.id) })
      : Object.freeze({ by: lookup.by, object: readObject(lookup.id) }),
    sources: Object.freeze(observations.map(source => Object.freeze({
      source: source.source,
      revision: source.revision ?? null,
      partialReason: source.coverage.state === "partial" ? source.coverage.reason : null,
      associations: Object.freeze(source.associations.map(row => Object.freeze({
        workload: Object.freeze(row.workload),
        object: readObject(row.object),
        ambiguity: row.interpretation.state === "ambiguous" ? row.interpretation.reason : null,
      }))),
    }))),
  });
}

/** An immutable source snapshot with lookups in both directions. */
export interface WorkloadAssociationIndex {
  workloadAssociations(lookup: AssociationLookup): AssociationReport;
  /** Releases Wasm storage. Previously returned reports remain usable. */
  close(): void;
}

/** Read-only workload relationships scoped to explicitly named authorities. */
export class AssociationEstate {
  readonly #authorities: string;
  readonly #binding: WorkloadAssociationBinding;

  private constructor(authorities: string, binding: WorkloadAssociationBinding) {
    this.#authorities = authorities;
    this.#binding = binding;
  }

  /** Open a scope using the currently registered Wasm module. */
  static open(authorities: Iterable<string>): AssociationEstate {
    if (!bindings) {
      throw localError("unsupported", "bigip.call.no-native", "register the workload association exports with useModule");
    }
    const names = Array.from(authorities, text);
    if (!names.length || names.some(name => !name.trim()) || new Set(names).size !== names.length) {
      throw argumentError("expected distinct estate authorities");
    }
    return new AssociationEstate(JSON.stringify(names), bindings);
  }

  /** Index a saved source snapshot. Only the matching rows are returned for each lookup. */
  index(sources: readonly AssociationSource[]): WorkloadAssociationIndex {
    const encoded = evidence(sources);
    const native = call(() => new this.#binding.NativeAssociationIndex(this.#authorities, encoded));
    let open = true;
    return Object.freeze({
      workloadAssociations(lookup: AssociationLookup) {
        if (!open) throw argumentError("the workload association index is closed");
        const selected = selector(lookup);
        return report(call(() => native.lookup(selected)));
      },
      close() {
        if (open) {
          open = false;
          native.free();
        }
      },
    });
  }

  /** Ask a trusted host for exact evidence, then validate it locally. */
  async workloadAssociations(
    lookup: AssociationLookup, resolver: AssociationResolver, signal?: AbortSignal,
  ): Promise<AssociationReport> {
    signal?.throwIfAborted();
    if (typeof resolver !== "function") throw argumentError("expected a workload association resolver");
    const selected = selector(lookup);
    const { verify } = this.#binding;
    const canonical = report(call(() => verify(this.#authorities, selected, "[]"))).lookup;
    let sources;
    try {
      sources = await readFromHost(async () => resolver(canonical, signal), signal);
    } catch (cause) {
      signal?.throwIfAborted();
      throw makeError({
        kind: "error", class: "invalid", code: "bigip.observation.invalid",
        message: "the workload association resolver did not finish its answer", retry: "never", delivery: "not-sent",
      }, { cause });
    }
    const encoded = evidence(sources);
    signal?.throwIfAborted();
    return report(call(() => verify(this.#authorities, selected, encoded)));
  }
}
