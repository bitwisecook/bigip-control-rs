// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The values in a component. The generated types of each kind use them.

import type { KindName as CatalogueKind } from "../model/_catalogue.mjs";
import type { SecretToken } from "../secret/index.mjs";

/** The names that a document has: the kind of each component, its dimensions and its roles. */
export interface Scope {
  readonly kinds: { readonly [component: string]: string };
  readonly dimensions: string;
  readonly roles: string;
}

/** The words that the catalogue knows, or another text. An editor suggests the words. */
export type Word<W extends string> = W | (string & {});

/** The full path of an object, such as `/Common/http`. */
export type Path = `/${string}`;

/**
 * The components of one of the kinds. A component of a composite kind has the components of its pack, such as
 * `web.pool`.
 */
export type NameOf<S extends Scope, Kind extends string> = string extends keyof S["kinds"] ? string : {
  [Name in keyof S["kinds"] & string]: S["kinds"][Name] extends Kind ? Name
    : S["kinds"][Name] extends CatalogueKind ? never : `${Name}.${string}`;
}[keyof S["kinds"] & string];

/** The value of a dimension of the document, for this instance of the component. */
export type FromDimension<S extends Scope> = { readonly dimension: S["dimensions"] };
/** A value that the host knows only after another resource applies. A document with one cannot run. */
export type Deferred = { readonly deferred: string };
/** A component of the document. */
export type Ref<S extends Scope, Kind extends string> = { readonly ref: NameOf<S, Kind> };

/** A value of a field. Null clears the field, if BIG-IP lets it be empty. */
export type Value<S extends Scope, T> = T | FromDimension<S> | Deferred | null;
/** One object: a component, or the full path of an object that the document does not make. */
export type Link<S extends Scope, Kind extends string, W extends string = never> =
  Ref<S, Kind> | Path | W | FromDimension<S> | null;
/** Objects in order: components, or full paths of objects that the document does not make. */
export type Links<S extends Scope, Kind extends string, W extends string = never> =
  readonly (Ref<S, Kind> | Path)[] | Ref<S, Kind> | W | null;
/** Components in order. A path does not tell the kind of the object, so an object that the document does not make is a borrowed component. */
export type Refs<S extends Scope, Kind extends string, W extends string = never> =
  readonly Ref<S, Kind>[] | Ref<S, Kind> | W | null;
/** The members of a SNAT pool: components, full paths or IP addresses. */
export type Addresses<S extends Scope, Kind extends string> =
  readonly (Ref<S, Kind> | (string & {}))[] | Ref<S, Kind> | null;
/** Components in order. */
export type Names<S extends Scope, Kind extends string> = NameOf<S, Kind> | readonly NameOf<S, Kind>[];

/** A secret by its name, or by its location in a source. No document has the value of a secret. */
export type Secret = SecretToken | { readonly secret: string; readonly source?: string; readonly version?: string };

/** The records of a data group: the data of each key. A null record has no data. */
export type Records = { readonly [key: string]: string | number | boolean | null };

/** An entry in an object that joins the component and one at the other end. */
interface Ends<S extends Scope, To extends string, Through extends string> {
  /** The component at the other end. */
  readonly to: NameOf<S, To>;
  /** The kind of the entry. */
  readonly through: Through;
  /** The path of the object that holds the entry. */
  readonly name: string;
}

/** A bridge of a DNS pool. `Entry` has the fields of the entry, and `Member` those of the pool member. */
export type ServerBridge<S extends Scope, To extends string, Through extends string, Entry, Member> =
  Ends<S, To, Through> & {
    /** The name of the entry. The default is the path of `to`. */
    readonly entry?: string;
  } & (
    | { readonly management?: "borrowed"; readonly spec?: never; readonly member?: never }
    | { readonly management: "managed"; readonly spec?: Entry; readonly member?: Member }
  );

/** A bridge of a virtual server to a WAF policy. `Rule` has the fields of the rule of an LTM policy. */
export type RuleBridge<S extends Scope, To extends string, Through extends string, Rule> =
  Ends<S, To, Through> & {
    /** The name of the rule. */
    readonly entry: string;
  } & (
    | { readonly management?: "borrowed"; readonly spec?: never }
    | { readonly management: "managed"; readonly spec: Rule }
  );
